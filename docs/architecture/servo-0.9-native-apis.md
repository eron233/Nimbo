# Servo 0.9 no Windows: reaproveitamento verificável e limites

**Revisão técnica, 25/12/2026.** Base Nimbo `7f3d2bba1b07ba43243729a81767b82b3740b7ca`.
Não habilita navegação pública, não muda o motor e não autoriza copiar código de terceiros.
O recorte de integração abaixo usa apenas APIs públicas da dependência já existente.

## Referências primárias e a decisão sobre isolamento

- A crate `servo` 0.9.0 e `servo-constellation` 0.9.0 declaram MPL-2.0.
  Os arquivos `.cargo_vcs_info.json` das duas apontam para o mesmo commit:
  [Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8).
  São as fontes que interessam ao Cargo.lock do Nimbo (não o código corrente flutuante).
- [`sandboxing.rs` nesse commit](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/constellation/sandboxing.rs):
  em Windows, o caminho `spawn_multiprocess` cria `Process::Unsandboxed`.
  A seleção da sandbox existente retorna erro nos alvos Windows. Portanto, o
  [suporte multiprocess anunciado pelo Servo em julho de 2025](https://servo.org/blog/2025/07/17/this-month-in-servo/)
  não é sandbox de segurança.
- [Verso, snapshot eb719bdd](https://github.com/versotile-org/verso/tree/eb719bdd6c7b4a22b640d33ea55c6d440a5a850d):
  o projeto original está arquivado desde outubro de 2025; seu README deixa o
  isolamento em todas as plataformas como objetivo. A
  [retrospectiva oficial do Servo](https://servo.org/blog/2024/09/11/building-browser/)
  descreve como Verso ajudou a transformar a API de embedding em `WebView` e
  reconhece a necessidade de estender o isolamento ao Windows. Reaproveitar a API
  atual e seus testes é mais barato que importar a implementação antiga do browser.
- [Fandhe, snapshot 8b1c860](https://github.com/Fandhe-AI/fandhe-browser/tree/8b1c860e17d514bfc691fc917cefebbd086942c1)
  é uma referência interessante por usar a mesma versão Servo.
  Seu [manifesto do host](https://github.com/Fandhe-AI/fandhe-browser/blob/8b1c860e17d514bfc691fc917cefebbd086942c1/servo-host/Cargo.toml)
  seleciona `no-wgl` e `ipc-channel/force-inprocess` no Windows, porém a
  [implementação de isolamento](https://github.com/Fandhe-AI/fandhe-browser/blob/8b1c860e17d514bfc691fc917cefebbd086942c1/crates/fandhe-browser-render/src/host_process/isolation.rs#L1374)
  ainda responde `UnsupportedPlatform` nesse sistema. Um único host de renderização
  isolado do sistema seria uma arquitetura diferente, não prova isolamento entre
  sites. Não substituir o IPC multiprocess do Nimbo por `force-inprocess` para
  contornar o problema.
- [/ipc-channel, discussão de multiplexação](https://github.com/servo/servo/discussions/43211):
  há experimentos de redução da quantidade de canais nativos; não equivalem a um
  transporte comprovadamente seguro para peers não confiáveis. Persistem desafios
  de direcionalidade, transferência de receptores e limite de recursos.
  Manter o broker de handles por conexão e os gates do Nimbo.

## APIs nativas que evitam duplicar código no Nimbo

| Necessidade | Ponto no Servo 0.9 | Situação/limite |
| --- | --- | --- |
| Navegação e histórico de sessão | [WebView](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/servo/webview.rs): `load_request`, `go_back`, `go_forward`, `clear_session_history` | Já usado para voltar/avançar. O reset nativo é assíncrono; não deve ser confundido com limpar histórico de visitas do perfil. Novo contrato testa o reset. |
| Limpar armazenamento | [SiteDataManager](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/servo/site_data_manager.rs): `StorageType::{Cookies,Local,Session}`, `site_data`, `clear_site_data`, `clear_cookies` | A ação Nimbo permite escolher e confirmar essas categorias independentemente, e informa a contagem dos registros retornados após a limpeza. Não abrange IndexedDB, CacheStorage nem service workers. A fonte publicada de Servo 0.9 só possui essas três flags; APIs internas de IndexedDB e CacheStorage operam por origem/nome e não oferecem limpeza global ao embedder. Páginas ativas podem recriar dados. Não é garantia de apagamento forense. |
| Cache HTTP e estado online | [NetworkManager](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/servo/network_manager.rs): `cache_entries`, `clear_cache`, `set_online_state`, `store_http_cache_to_disk` | Cache HTTP em memória por padrão; cache em disco é trabalho em andamento no upstream. Nimbo não deve confundir cache HTTP com CacheStorage. `set_online_state` só declara o estado a sites, não substitui bloqueio real de rede. |
| Sessões de login por espaço | `WebViewBuilder` e `Servo::new` | WebViews da mesma instância compartilham os resource/storage threads. `Servo::new` inicializa opções globais e preferências globais; a configuração não é isolada por instância. No estado atual, separar perfis/logins de verdade exige processos de host independentes ou implementação upstream de partições, com testes de não vazamento. Espaços apenas visuais não isolam cookies. |
| Media e trabalho em abas | `WebView::notify_media_session_action_event`; `WebViewDelegate::notify_media_session_event` | Já há observação de reprodução para suspensão de abas; validar vídeo, áudio, WebRTC, codecs e controles de sessão com fixtures/contas sintéticas antes de prometer compatibilidade. |
| Acessibilidade e zoom | `WebView::set_accessibility_active`, `accesskit_tree_id`, `set_page_zoom`, `notify_input_event` | Usar APIs nativas em vez de simular navegação com JS. Nimbo já integra zoom e AccessKit; permanece necessário homologar com leitor de tela real Windows. |
| Conteúdo injetado e busca | `UserContentManager`, `evaluate_javascript` | Não confundir script de embedder com contexto JS independente ou resultado confiável. A busca atual roda no documento e pode ser observada/falseada; não enviar segredos. API de busca nativa isolada deve ser tratada como trabalho futuro. |
| Frames e captura | `WebView::paint`, `take_screenshot` | O screenshot espera condições de carregamento e renderização; a rota testada de pixel em `tests/engine.rs` é independente desse callback. Não assumir prazo de conclusão para página adversária. |

## Prova de integração deste recorte

Em Windows x64, após o build já previsto na CI:
```powershell
cd apps/nimbo-desktop
cargo +1.95.0 test --locked --release --test engine
```

O módulo `tests/servo_contracts/mod.rs` roda no mesmo executável de teste
multiprocess e no mesmo `Servo 0.9`. Servidores HTTP em loopback; páginas
e chaves sintéticas. Valida:

1. Controles positivos: localStorage, sessionStorage e cookie existem de fato;
   o cache HTTP tem uma entrada real servida com cabeçalho de validade.
2. Duas WebViews na mesma origem compartilham localStorage e cookies, mas não
   sessionStorage; outro porto em loopback tem Web Storage distinto.
   Cookies não são separados por porto: a prova não testa partição anti-tracking.
3. A mesma função Rust da ação de privacidade testa separadamente cookies, localStorage, sessionStorage e cache HTTP; as outras categorias devem conservar seus dados sintéticos. A seleção vazia não altera nada. Depois o teste limpa todas as categorias suportadas e consulta novamente o motor e os documentos. Fixtures opcionais de IndexedDB e CacheStorage, somente se criadas pela API Web do próprio teste, verificam que os dados excluídos do escopo permanecem; se a API/seed falhar, esse subteste é explicitamente inconclusivo, não aprovação.
4. O reset de histórico de sessão nativo mantém a URL corrente e remove a
   possibilidade de navegar para trás e para frente.

A aprovação desses testes não prova isolamento de processos, proteção de contas,
rede pública, exclusão de IndexedDB/CacheStorage/service workers, WPT completo ou desempenho no PC de referência.
**Estado:** fonte conferida contra Servo 0.9 e arquivos Rust analisados por rustfmt;
execução no runner Windows ainda pendente. Não foi compilado o navegador inteiro no host de estudo.
