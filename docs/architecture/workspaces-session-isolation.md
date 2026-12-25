# Espaços de trabalho e contas isoladas no Nimbo (Windows)

**Mapa técnico, não implementação.** Base Nimbo `4dd5cee2cdbcb18abbaac75b8d9c2017c86c56fd`, Servo 0.9.0. Não altera o gate de navegação externa, não promete que contas Google funcionem e não introduz outra estrutura de perfil.

## Decisão de desenho

Há dois usos do mesmo conceito de espaço de trabalho:

- **Organização visual:** grupos/abas/favoritos organizados dentro do mesmo perfil. Os sites continuam a compartilhar cookies e armazenamento por origem conforme o motor.
- **Identidade independente:** outro perfil local, com seu próprio processo principal, diretório e estado do motor. Um usuário pode abrir o mesmo site em ambas as identidades e fazer login separadamente. A interface pode apresentar ambos como espaços, sem duplicar perfis em um segundo sistema de contas.

Não anunciar “contas separadas” para grupos de abas que pertencem à mesma instância Servo. `sessionStorage` separado entre abas não implica cookies ou `localStorage` separados.

## Limite comprovado nas fontes fixadas

As crates `servo`, `servo-config` e `servo-constellation` 0.9.0 têm o mesmo SHA em `.cargo_vcs_info.json`: [Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8). Callsites abaixo verificados nos pacotes publicados (fonte, não execução):

| Fonte 0.9.0 | Evidência |
| --- | --- |
| [servo/webview.rs — `WebView::new`, `WebViewBuilder`](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/servo/webview.rs) | O builder recebe um `Servo` e contexto de desenho. Os campos e `NewWebViewDetails` não contêm ID de perfil/partição de storage. Novo WebView superior envia `NewWebView` à mesma constellation. |
| [constellation/constellation.rs — `handle_new_top_level_browsing_context`](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/constellation/constellation.rs) | A criação de contexto superior fixa `is_private = false` e passa esse valor para o pipeline. Não há escolha de N containers no builder público. |
| [constellation/event_loop.rs — `EventLoop::spawn`](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/constellation/event_loop.rs) | Seleciona somente os pares de threads públicas/privadas de rede e storage da constellation. |
| [servo/servo.rs — `Servo::new`](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/servo/servo.rs) | Cria os resource/storage threads com `opts.config_dir` e `temporary_storage`, liga-os à constellation e ao SiteDataManager. Inicializa também opções e preferências **globais**; clonar Servo só clona seu handle. |
| [config/opts.rs — `OPTIONS`, `initialize_options`](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/config/opts.rs) | `OnceLock<Opts>` global, inicialização única e segunda chamada falha com `Already initialized`. Não se pode iniciar Servo A e B no mesmo processo simplesmente usando dois builders. |
| [servo/site_data_manager.rs — `cookies_for_url`, `set_cookie_for_url`, `clear_site_data`](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/servo/site_data_manager.rs) | APIs de cookies operam no jar público; inspeção/limpeza combinam os pares públicos/privados. Não oferecem chave de workspace e não devem ser usadas para trocar/copiar logins. |

No Nimbo, [`browser.rs`](../../apps/nimbo-desktop/src/browser.rs), `Browser::new`, já passa `profile.dir().map(|d| d.join("engine"))` à configuração do motor. [`engine.rs`](../../apps/nimbo-desktop/src/engine.rs), `engine::start`, usa `config_dir = data`, `temporary_storage = data.is_none()` e uma única instância Servo por processo. O código vendorizado de [rede](../../apps/nimbo-desktop/vendor/servo-net/resource_thread.rs), `create_http_states` e `CoreResourceMsg::Exit`, lê/grava `cookie_jar.json`, `auth_cache.json` e `hsts_list.json` no config_dir definido; o jar interno privado começa vazio. Nesse estágio, `--private` usa um processo com configuração temporária, não transforma um WebView comum em container privado. Armazenamento temporário não garante ausência de arquivos transitórios durante a execução nem apagamento forense.

O contrato real já existente [`tests/servo_contracts/mod.rs`](../../apps/nimbo-desktop/tests/servo_contracts/mod.rs) verifica cookies/localStorage compartilhados entre WebViews da **mesma origem** e sessionStorage separado. Outra porta separa a origem do Web Storage, mas não separa cookies HTTP por si só. Isso não é teste de isolamento entre perfis.

## Caminho mínimo de implementação (ainda pendente)

1. Reutilizar o perfil já existente (`--profile`) como unidade da identidade. Espaço isolado é referência a um perfil, e espaço visual é organização dentro dele. Um perfil não é duplicado para cada workspace visual.
2. Criar identificador interno de perfil e diretório local por usuário. Validar raiz, volume, aliases/reparse points e impedir raízes iguais ou aninhadas. Adquirir lock de escrita exclusivo do perfil antes de abrir arquivos ou iniciar Servo; manter a posse até o encerramento do motor. Reabrir uma identidade em uso deve focar a janela já existente ou recusar abertura concorrente. A lease exclusiva do Windows foi adicionada antes de Profile::open; ainda falta homologá-la com processos reais e bloquear raízes aninhadas/aliases hostis. Não é uma fronteira contra um processo malicioso da mesma conta.
3. Abrir janela em processo Nimbo independente com o diretório escolhido explicitamente. Cada processo inicia um único Servo com seus próprios recursos e storage; nunca transferir handles, dados de renderer, jar de cookies ou credenciais entre identidades. Não compartilhar dados brutos via IPC. Se for desejada uma única janela no futuro, ela precisará coordenar hosts separados e IPC restrito, não dois Servo no mesmo processo.
4. O usuário entra no serviço pela interface normal, separadamente em cada perfil. Não importar cookies, tokens OAuth, senhas de outros navegadores ou cache de autenticação; não contornar políticas de cliente/redirect do Google ou consentimento OAuth. Migração de favoritos e histórico por arquivo autorizado continua independente da autenticação.
5. Antes de abrir sites públicos, validar os gates atuais de sandbox/rede/IPC (processos separados **não** equivalem a fronteira de segurança contra renderers comprometidos). Auditar ACLs locais, proteção do estado de sessão em repouso e encerramento/crash. O gerenciador de senhas explícito não protege automaticamente o jar de cookies do motor.

## Prova prática proposta — apenas Windows x64 / dados sintéticos

Estender o executável de teste real `tests/engine.rs` com uma fase filha explícita de QA. O pai mantém **um único servidor loopback e a mesma origem/porta** durante todas as fases; cada filho inicia Servo uma única vez, com Host.public_web=false e diretório temporário escolhido pelo harness. Usar apenas perfis sintéticos em raiz recém-criada, nunca o perfil padrão do usuário. Preservar a entrada `--content-process` do Servo. Não gravar valores de cookies ou credenciais no relatório: apenas contagens/resultado de asserts.

| Fase | Verificação exigida |
| --- | --- |
| A e B separados | A grava marcador sintético em cookie persistente (Max-Age), localStorage e sessionStorage; segunda aba A confirma somente o compartilhamento esperado. B, em processo simultâneo e **mesma origem**, não enxerga nenhum marcador A. B grava valores próprios e A continua vendo os seus. A página e o servidor loopback conferem apenas os marcadores da fixture; cookies de subrequisição também precisam ser testados. |
| Reabertura | Encerrar corretamente A e B, aguardando todos os handles WebView/Servo serem destruídos e o processo sair (a gravação do jar ocorre no shutdown). Reabrir A: volta somente cookie persistente/localStorage A; sessionStorage não deve ser tratado como persistente. Reabrir B: volta somente B. |
| Privado | Executar novo processo temporário com os mesmos endereços, sem qualquer marcador A/B. Gravar dados próprios; sair; outro privado começa vazio, enquanto os persistentes permanecem intactos. Não afirmar garantia forense. |
| Colisão | Tentativa simultânea de abrir exatamente o mesmo perfil persistente e alias do mesmo diretório deve ser bloqueada/focada antes de qualquer modificação. Testar crash do proprietário, liberação do lock pelo SO e recuperação sem apagar dados de outros perfis. |
| Superfície extra | IndexedDB, CacheStorage, service workers, cache HTTP, autenticação HTTP e outros armazenamentos devem ser os próprios testes/sistemas de cobertura, se suportados. Se indisponíveis, relatar explicitamente, não aprovar por inferência. |
| Limite de rede | Todas as requisições ficam no loopback. A configuração de navegação pública permanece inalterada. Nenhuma conta Google, token real, OAuth externo ou dado pessoal participa dos testes. |

O teste acima mede separação funcional de sessões, não substitui testes de comprometimento de processo, segurança de IPC, ACLs, autorização ou WPT. O histórico de testes existente prova apenas o comportamento compartilhado dentro de um Servo. **Estado desta decisão:** mapeamento da fonte publicado e proposta de teste; não há novo código de isolamento nem prova executada de perfis independentes nesta rodada.
