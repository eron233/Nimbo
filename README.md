# Nimbo

**Um navegador independente. Familiar como o Chrome. Projetado em Rust para devolver recursos e privacidade ao usuário.**

[![Status](https://img.shields.io/badge/status-design%20%2F%20pre--alpha-orange)](#estado-do-projeto) [![Language](https://img.shields.io/badge/language-Rust-dea584)](https://www.rust-lang.org/) [![Platform](https://img.shields.io/badge/initial%20platform-Windows%20x64-blue)](#plataformas)

> **Estado em 28/12/2026 (dev, Windows x64):** o navegador [apps/nimbo-desktop](apps/nimbo-desktop) roda inteiro dentro de um AppContainer do Windows, com Job Object, e só nessa caixa abre sites públicos, com aprovação do mantenedor em 28/12/2026. A [CI `48b60ed`](https://github.com/eron233/Nimbo/actions/runs/52267845549) provou no Windows real: a caixa nega arquivos do usuário, abrir o intermediário, loopback, rede local, iniciar programas e ler o ambiente; `https://example.com` abre; download, importação e fechamento funcionam dentro da caixa; o cofre fica fora do perfil. Fora da caixa (`NIMBO_SEM_ISOLAMENTO=1`) vale o laboratório antigo, só loopback. **Limites:** todas as páginas rodam num só processo dentro da caixa, então um site não fica isolado de outro (o desenho por site de [windows-page-isolation-design](docs/superpowers/specs/2026-12-22-windows-page-isolation-design.md) segue pendente); sem auditoria independente; extensões ficam fora desta versão. Não use com contas ou dados pessoais. Detalhes e evidências em [apps/nimbo-desktop/README.md](apps/nimbo-desktop/README.md#sites-externos).
>
> **Histórico até 26/12/2026:** [apps/nimbo-desktop](apps/nimbo-desktop) usa Servo 0.9. [CI `0865557`, 26/12/2026](https://github.com/eron233/Nimbo/actions/runs/51894482022): 98 testes Rust (89 biblioteca + 9 binário) e 10/10 categorias de QA real aprovadas na mesma rodada, inclusive pacote portátil, perfis independentes, importação e downloads com consentimento, busca/zoom, suspensão, motor local, TLS e CSS/Canvas/SVG. [Evidências](https://github.com/eron233/Nimbo/actions/runs/51894482022/artifacts/17890449844). O zoom foi verificado após suspensão e reinício real, mantendo a outra aba em 100%. O [commit `bec6746`](https://github.com/eron233/Nimbo/actions/runs/51897218333) repetiu os 98 testes e as dez categorias aprovados; [15 testes do laboratório isolado](https://github.com/eron233/Nimbo/actions/runs/51897218292) também passaram, incluindo encerramento cooperativo. A [rodada posterior `7bdeb31`](https://github.com/eron233/Nimbo/actions/runs/51900396080) aprovou 101 testes Rust, sugestão de histórico por teclado e 8/10 categorias: a ativação do menu de suspensão não produziu o aviso/recarregamento exigido, e o caso Salvar perdeu o foco antes do primeiro GET. Os três outros casos de download passaram. A [correção `683fdf3`](https://github.com/eron233/Nimbo/actions/runs/51903474304) voltou a aprovar os 101 testes e as dez categorias gráficas na mesma rodada, com recarga real da aba elegível e quatro casos de download. [Evidências](https://github.com/eron233/Nimbo/actions/runs/51903474304/artifacts/17895425978). A [rodada `66773a1`](https://github.com/eron233/Nimbo/actions/runs/51906500367) manteve 101 testes Rust e 9/10 categorias: Salvar não recebeu URL porque o HWND ainda mudou no startup; Cancelar, Recusar e destino existente passaram. A [revisão `6bce9f8`](https://github.com/eron233/Nimbo/actions/runs/51909700034) confirmou novamente 101 testes e dez categorias, inclusive as quatro variantes de download. [Evidências](https://github.com/eron233/Nimbo/actions/runs/51909700034/artifacts/17897533054). A falha intermitente anterior da primeira janela não ocorreu nas três rodadas bem-sucedidas; a causa ainda não está comprovada. A [revisão `2ee5d09`](https://github.com/eron233/Nimbo/actions/runs/51912858372) aprovou 103 testes Rust e as dez categorias gráficas, inclusive a preservação do formulário editado com alteração de URL no mesmo documento. A [rodada `d3ec3fb`](https://github.com/eron233/Nimbo/actions/runs/51916129073) aprovou 103 testes Rust e 9/10 categorias: os dois perfis persistentes passaram, mas a primeira janela privada não exibiu título/pixels antes do timeout; a causa não está demonstrada. [Evidências](https://github.com/eron233/Nimbo/actions/runs/51916129073/artifacts/17899858346). Na mesma revisão, [19 testes e as provas IPC do laboratório AppContainer](https://github.com/eron233/Nimbo/actions/runs/51916129094) passaram, inclusive a atribuição de escopos independentes aos receptores. A [revisão `1903e4b`](https://github.com/eron233/Nimbo/actions/runs/51919240847) aprovou 105 testes Rust e 10/10 categorias: os dois lançamentos privados passaram, inclusive ausência de cache HTTP em disco na raiz temporária sintética enquanto ativos e após fechar. [Evidências](https://github.com/eron233/Nimbo/actions/runs/51919240847/artifacts/17900448665). Os [19 testes do isolamento experimental](https://github.com/eron233/Nimbo/actions/runs/51919240759) também passaram nesse SHA. Isso não determina a causa da inicialização privada intermitente anterior. Até 26/12 a navegação pública ficava desabilitada; o estado atual está no parágrafo acima.
>
> **Laboratório anterior:** primeiro núcleo experimental Rust, com modelo de abas, histórico e navegação pendente em memória e 85 testes unitários do núcleo aprovados em Windows e Linux, mais smoke de janela nativa, projeção de texto DOM e transferência de pixels por CPU aprovados no Windows. Não há executável distribuído nem instalação.
>
> **Novo no laboratório:** reabrir a última aba fechada recupera o histórico confirmado da sessão, sem salvar em disco ou retomar pedidos pendentes. O núcleo passou com 91 testes no Linux; o botão Reopen foi ligado no código Win32, ainda sem execução nativa desta revisão. Isso não fecha a auditoria nem prova restauração após reinício.
> O código do laboratório Windows também mapeia Ctrl+T, Ctrl+W, Ctrl+Shift+T e Ctrl+[Shift+]Tab. A rotação mantém o histórico e passa nas duas pontas; a entrega de teclas e foco na janela real ainda não foi executada.

**English summary:** Nimbo is a proposed free, open-source, Rust-first web browser designed to reproduce the familiar Chrome workflow without advertising, commercial profiling or behavioral telemetry. Its long-term goal is an independent Rust web engine, with strong sandboxing, broad web compatibility, native ad blocking and adaptive resource management. Windows x64 is the initial target. No binary is currently available.

## Sumário

- [Por que o Nimbo existe](#por-que-o-nimbo-existe)
- [Princípios](#princípios)
- [Estado do projeto](#estado-do-projeto)
- [Experiência de navegação](#experiência-de-navegação)
- [Arquitetura](#arquitetura)
- [Estratégia de reimplementação em Rust](#estratégia-de-reimplementação-em-rust)
- [Desempenho adaptativo](#desempenho-adaptativo)
- [Privacidade e publicidade](#privacidade-e-publicidade)
- [Migração e sincronização](#migração-e-sincronização)
- [Segurança](#segurança)
- [Compatibilidade](#compatibilidade)
- [Plataformas](#plataformas)
- [Metas e metodologia de desempenho](#metas-e-metodologia-de-desempenho)
- [Estrutura proposta do repositório](#estrutura-proposta-do-repositório)
- [Roadmap](#roadmap)
- [Instalação e compilação](#instalação-e-compilação)
- [Contribuições](#contribuições)
- [Licença e independência](#licença-e-independência)

## Por que o Nimbo existe

A navegação moderna compete por memória, processamento, energia e armazenamento com as aplicações que as pessoas realmente precisam utilizar. Em uma máquina com recursos limitados, abrir documentos, ouvir música, navegar em várias abas e trabalhar em um aplicativo CAD pode tornar todo o sistema pouco responsivo.

O Nimbo pretende otimizar a experiência completa do computador, não somente a velocidade isolada de uma página web. A interface será familiar para quem utiliza o Chrome, mas o projeto terá nome, marca, implementação e política de privacidade próprios.

## Princípios

1. Gratuito, inclusive para uso comercial, conforme a licença final.
2. Código aberto e decisões de engenharia documentadas.
3. Rust como linguagem do código próprio de produção; dependências não Rust auditadas, com eliminação progressiva quando viável.
4. Motor web independente, sem Chromium ou Electron como dependência final.
5. Nenhuma publicidade introduzida pelo navegador, venda de dados, perfil publicitário ou telemetria comportamental.
6. Bloqueio nativo de anúncios, rastreadores e pop-ups abusivos, habilitado por padrão.
7. Segurança, acessibilidade e integridade dos dados não podem ser sacrificadas por benchmarks.
8. Nenhuma conta obrigatória; funcionamento local por padrão.
9. Fidelidade funcional ao Chrome, com recursos visuais originais e identidade independente.
10. Resultados de desempenho reproduzíveis; nenhuma promessa de economia sem medição.
11. Eficiência permanente, independentemente do hardware: minimizar o consumo total de recursos sem reduzir funcionalidade, segurança, conformidade ou acessibilidade; capacidade disponível não justifica desperdício.
12. Windows x64 é o único alvo ativo nesta fase; outras plataformas ficam suspensas até nova decisão do mantenedor. Preservar código portável e evidências anteriores.

## Estado do projeto

| Área | Situação |
| --- | --- |
| Especificação e princípios | Documentados neste README |
| Inventário Chromium (etapa 1 operacional) | Iniciado: [mapa de 50 áreas](docs/architecture/01-chromium-inventory.md); auditoria detalhada pendente |
| Núcleo experimental | Código em [nimbo-core](crates/nimbo-core/src/lib.rs); compilação de laboratório aprovada em Windows/Linux |
| Testes unitários | 85 do núcleo aprovados em cada plataforma; [execução CI](https://github.com/eron233/Nimbo/actions/runs/50579549200) |
| Interface nativa | Protótipo Win32 offline com smokes nativos. A fixture do renderizador separado responde à roda, à rolagem por teclado e à ativação de links internos por mouse ou teclado. A homologação visual continua pendente. |
| Rasterização CPU | [Superfície experimental](crates/nimbo-core/src/raster.rs), retângulos, recorte e mistura alfa; transferência GDI testada |
| DOM e HTML experimental | [Parser restrito a fixtures](crates/nimbo-core/src/dom.rs), árvore documental e projeção de texto; DOCTYPE e entidades numéricas aprovados em [CI](https://github.com/eron233/Nimbo/actions/runs/50859522016); suporte inerte a head/title/meta e exclusão de metadados do layout aprovados em [CI](https://github.com/eron233/Nimbo/actions/runs/50859858322); não conforme HTML5. O renderizador separado usa html5ever 0.35.0 via scraper 0.24.0 para projetar a fixture de transporte num DOM inerte. |
| CSS e layout experimental | [Estilo](crates/nimbo-core/src/style.rs) e [layout](crates/nimbo-core/src/layout.rs), subconjunto de propriedades, fluxo em blocos, texto inline e Flexbox inicial via Taffy. O renderizador da fixture aplica folhas do head em ordem de documento e estilos inline na cascata. Aceita cores nomeadas, hexadecimais e rgb() com transparência. Pixels validados no Windows |
| Tipografia experimental | [Glifos 5x7](crates/nimbo-core/src/font.rs) nas páginas legadas e Noto Sans vetorial na fixture do worker. Shaping, kerning e bidi pendentes. |
| Imagens experimentais | PNG embutido em data URL na fixture Win32, com composição alfa e limites de decodificação. Recursos externos continuam desabilitados. |
| JavaScript experimental | [Boa 0.22.0 em laboratório separado](experiments/js), 21 testes JS e oito integrações de processo aprovados em Windows/Linux; fixture WebAssembly via wasmi 2.0.6 aprovada localmente no Windows, inclusive em AppContainer; [CI dos limites Windows aprovada](https://github.com/eron233/Nimbo/actions/runs/50640816422). Lockfile versionado. |
| Rede HTTPS (diagnóstico Windows) | [CI do motor Servo](https://github.com/eron233/Nimbo/actions/runs/51885349258): TLS 1.3 local com CA descartável de teste, página confiável renderizada, certificado de hostname incorreto rejeitado antes de HTTP. A prova não habilita navegação pública. |
| Renderizador em processo separado | Novo protótipo [nimbo-render-worker](crates/nimbo-core/src/bin/nimbo-render-worker.rs): recebe exclusivamente fixture sintética e retorna pixels de geometria fixa por IPC; pipeline de dois subprocessos aprovado em [CI](https://github.com/eron233/Nimbo/actions/runs/50860435760) e transferência GDI aprovada em [CI](https://github.com/eron233/Nimbo/actions/runs/50861072433). Janela usa pixels do worker no smoke sintético; modo separado de atestação AppContainer implementado, [fixture de atestação aprovada](https://github.com/eron233/Nimbo/actions/runs/50861469953/job/156984152504). O smoke local integrado verificou o transporte sintético, o IPC sob AppContainer e a transferência dos pixels ao DIB da janela. |
| Navegador com janela | [apps/nimbo-desktop](apps/nimbo-desktop): janela, abas, barra de endereço, favoritos, histórico, sessão, temas, modo privado, busca/zoom, suspensão, importação e downloads locais com consentimento. [QA real Windows](https://github.com/eron233/Nimbo/actions/runs/51894482022): todas as dez categorias passaram, inclusive pacote portátil e perfis independentes; homologação no PC de referência pendente. Sem extensões, impressão, atualização automática ou instalador. |
| Motor web completo | Servo 0.9.0 adotado como peça substituível ([design](docs/superpowers/specs/2026-12-22-nimbo-servo-browser-design.md)); inclui SpiderMonkey em C++. Auditoria de 2026-12-22: 2 vulnerabilidades médias em dependências do Servo (`cookie` 0.16.2, RUSTSEC-2026-0594; `libsqlite3-sys` 0.36.0, RUSTSEC-2026-0459), que dependem de atualização do Servo, e 12 avisos de manutenção |
| Bloqueio de sites externos | Fora da caixa (laboratório, `NIMBO_SEM_ISOLAMENTO=1`), ativo em duas camadas (pedido e conexão); [teste automático](apps/nimbo-desktop/tests/engine.rs) cobre navegação, redirecionamento, fetch, imagem e WebSocket. Dentro do AppContainer, liberado só depois de o processo conferir o próprio token (28/12) |
| Sandbox e isolamento | Desde 28/12 o navegador inteiro roda num AppContainer por perfil (só internetClient), com Job Object, mitigações de processo e um intermediário fora da caixa para arquivos escolhidos pelo usuário, downloads e cofre ([`sandbox.rs`](apps/nimbo-desktop/src/sandbox.rs), [`broker.rs`](apps/nimbo-desktop/src/broker.rs)); [CI Windows `48b60ed`](https://github.com/eron233/Nimbo/actions/runs/52267845549). As páginas rodam num só processo dentro da caixa: não há isolamento entre sites. As provas anteriores de bootstrap do conteúdo Servo seguem no [laboratório](apps/nimbo-desktop/isolation/upstream-bootstrap-lab/README.md). |
| Sessão local Win32 (laboratório) | Snapshot opt-in de abas abertas, grupos, seleção, histórico e favoritos. Checkpoints agrupados e restauração verificada após encerramento abrupto de processo com arquivo sintético. |
| Perfis locais Win32 (laboratório) | Perfis nomeados com sessões separadas. Janela privada em processo próprio com estado volátil. |
| Bloqueio de anúncios | Integrado ao navegador, ligado por padrão, com exceção por site e lista própria inicial. Redirecionamento reavaliado pelo endereço corrente; o [teste local de motor Windows](https://github.com/eron233/Nimbo/actions/runs/51868996189) aprovou o contrato na fixture. Não prova cobertura da web inteira. |
| Migração e sincronização | Importação de histórico/favoritos via arquivo consentido, cancelamento, importação sintética real e indisponibilidade do intercâmbio no modo privado aprovados em [QA Windows](https://github.com/eron233/Nimbo/actions/runs/51885349258). Cofre local DPAPI (desde 28/12 em `%LOCALAPPDATA%\Nimbo\Cofres`, fora do perfil e fora do alcance da caixa) e componentes de perfil/download/dados/serialização SVG: [100 testes Windows aprovados em `2c8d09ce`](https://github.com/eron233/Nimbo/actions/runs/51883309703). Sincronização e transferência de sessões de terceiros não implementadas. |
| Extensões e DevTools | Planejadas; extensões ficam fora desta versão por decisão do mantenedor em 28/12 (o Servo 0.9 não roda extensões do Chrome) |
| Instalador Windows | Não disponível |
| Benchmarks | [Comparação hospedada Windows 2022, `66773a1`](https://github.com/eron233/Nimbo/actions/runs/51906500378): páginas sintéticas iguais, 12 execuções GUI aprovadas. Medianas privadas Nimbo/Chrome: 1 aba 104/240 MiB (1 par elegível); 3 abas 154/311 MiB e 10 abas 298/499 MiB (2 pares cada). Residente somado em 10: 563/1091 MiB. Algumas métricas inconclusivas; Chrome mais rápido na sequência de visita. [Protocolo e limites](apps/nimbo-desktop/windows/QA.md). Não é hardware de referência nem sites públicos. |

## Experiência de navegação

A referência funcional é o Chrome: barra de endereços integrada à pesquisa, abas horizontais, grupos de abas, favoritos, atalhos, menus de contexto, perfis locais, navegação privada e configurações familiares. Os ativos gráficos e a identidade do Nimbo serão próprios.

| Superfície | Escopo previsto |
| --- | --- |
| Janela principal | Abas, navegação, omnibox, favoritos, downloads, menus e indicadores de segurança |
| Nova aba | Pesquisa, atalhos locais, temas; nenhuma notícia patrocinada |
| Perfis | Perfis locais independentes, seleção e troca de perfil |
| Histórico e favoritos | Pesquisa, organização, exclusão e exportação |
| Senhas e preenchimento | Cofre protegido, consentimento, importação suportada |
| Configurações | Aparência, acessibilidade, pesquisa, permissões, privacidade, desempenho, idiomas e atualização |
| Sessões | Restauração após encerramento ou falha, grupos e abas fixadas |
| Extensões | Instalação, permissões, revisão, atualização e remoção |
| Ferramentas de desenvolvimento | DOM, console, rede, armazenamento, CSS e depuração |
| Conteúdo | PDF, impressão, mídia, tela cheia, downloads e seleção de arquivos |
| Segurança | Avisos de certificados, navegação insegura, permissões e isolamento |
| Migração | Assistente de importação em uma operação, com relatório do que requer ação manual |

A acessibilidade inclui navegação por teclado, leitores de tela, foco visível, escala de interface, contraste, zoom e compatibilidade com métodos de entrada do sistema operacional.

### Referências de outros navegadores — 25/12/2026

O foco continua Windows x64, com navegação pública segura antes do refinamento visual. Aproveitar técnicas e fluxos com implementação própria em Rust, sem substituir o Servo por Chromium/Gecko, copiar identidade visual, incorporar serviços residentes desnecessários ou afirmar equivalência sem testes. Revisar licenças de dependências e código reutilizado.

**Aprovado pelo mantenedor (Folio).** Projetar após o núcleo funcional, preservando a interface horizontal familiar como padrão:

- Espaços de trabalho opcionais, com abas, favoritos, sessão e logins separados quando escolhida a identidade isolada. Não confundir organização visual com isolamento de cookies/armazenamento.
- Prévia de links descartável, sob demanda, sem abrir nova aba permanente; não pré-carregar sites arbitrariamente.
- Tela dividida de até quatro páginas, com limite adaptativo de recursos e preservação de sessão após falhas.
- Barra lateral recolhível, abas verticais e atalhos de sites opcionais; nenhuma segunda interface obrigatória residente.
- Tema por papel de parede, calculado localmente ao mudar a imagem; cache de paleta, sem efeitos pesados ou monitoramento contínuo.

Referência: [Folio](https://github.com/folio-browser/desktop). Nenhum desses itens está sendo declarado implementado por esta decisão. Em 28/12 entrou só um recorte visual: tema escuro por padrão, página em cartão arredondado, abas em pílula e abas verticais opcionais (Configurações > "Abas na lateral"); em 29/12, campos e botões visíveis, favoritos da nova aba em blocos e abas lotadas mostrando ícone e nome (ainda sem print da janela real); espaços, prévia, tela dividida e tema por papel de parede seguem pendentes.

**Lições complementares a avaliar, sem duplicar o roadmap existente:**

| Referência | Lição aplicável ao Nimbo |
| --- | --- |
| [Chrome — isolamento](https://www.chromium.org/Home/chromium-security/site-isolation/) e [ciclo de vida](https://developer.chrome.com/docs/web-platform/page-lifecycle-api) | Autoridade do navegador e fronteiras por site; medir RAM/CPU por aba, congelar e descartar em etapas, preservar chamadas, áudio e dados não salvos. A arquitetura já exige esses controles: comprovar integração. |
| [Edge — controle de recursos](https://explore.microsoft.com/en-us/edge/features/resource-controls) | Orçamento adaptativo que respeita jogos e CAD, ações graduais em abas ociosas, indicação de pressão e exceções; sem limite rígido que derrube abas. |
| [Firefox — containers](https://support.mozilla.org/en-US/kb/how-use-firefox-containers) | Sessões independentes para múltiplas contas no mesmo site, storage isolado por contexto, site e origem; unificar com espaços do Folio, sem duplicar perfis. |
| [Brave — adblock Rust](https://github.com/brave/adblock-rust), [otimização de memória](https://brave.com/privacy-updates/36-adblock-memory-reduction/) | O Nimbo já usa adblock 0.13.11: evoluir bloqueio nativo e medir listas compactas, compartilhamento, cache de regras, filtros cosméticos e exceções. Revisar licenças de listas/scriptlets e não extrapolar economias anunciadas pelo Brave. |
| [Safari/WebKit — antirrastreamento](https://webkit.org/tracking-prevention/) | Particionar cookies, cache e storage de terceiros por contexto de primeiro nível; preservar login legítimo, exceções consentidas. |
| [Vivaldi — comandos rápidos](https://help.vivaldi.com/desktop/shortcuts/quick-commands/), [carregamento de abas](https://help.vivaldi.com/desktop/tabs/tab-features/) | Busca local unificada de abas, favoritos, histórico e comandos por teclado; restaurar espaços com abas em repouso sem recarregar tudo simultaneamente. |
| [Helium](https://helium.computer/) | Recursos opcionais sob demanda, interface sem distrações, nenhum serviço de fundo desnecessário, atualizações verificadas. |
| [Tor Browser — fingerprinting](https://support.torproject.org/tor-browser/features/fingerprinting-protections/) | Reduzir sinais identificadores com controle de compatibilidade e modo estrito opcional; não prometer anonimato nem integrar a rede Tor por padrão. |
| [Ladybird — motor independente](https://ladybird.org/posts/alpha/) | Conformidade Web Platform Tests e sites reais, testes WebDriver quando suportado, liberação por etapas com limitações explícitas; sem trocar Servo. |
| [Madify](https://github.com/madriztra/Madify-Source) | Controle direto de suspensão de abas e inicialização sob demanda. Usa o WebView2, portanto tamanho do executável não equivale a consumo total nem comprova um motor independente. Sem trocar Servo. |
| [RustyRelay](https://github.com/Sujalx77/RustyRelay) | Referência de interface Rust nativa e redução de atividade gráfica quando ociosa. É um transmissor de áudio, não navegador; o consumo divulgado pelo mantenedor não é benchmark do Nimbo. O Nimbo já usa espera orientada por eventos. |

Prioridade: isolamento e compatibilidade do Servo; filtragem nativa e gestão adaptativa; importação e contas separadas; produtividade/visual depois. Na homologação Windows comparar cargas equivalentes no hardware de referência (i3-2120, 8 GB, HD 2000), mesma métrica e configuração; não usar PSS de Linux/fixtures para afirmar vantagem sobre Chrome Windows real.

## Arquitetura

```mermaid
flowchart TD
    UI[Interface nativa] --> CORE[Processo confiável do navegador]
    CORE --> IPC[IPC validada]
    IPC --> R[Processos de renderização isolados por site]
    R --> DOM[HTML DOM CSS layout]
    R --> JS[JavaScript e WebAssembly]
    R --> COM[Composição gráfica]
    CORE --> NET[Serviço de rede]
    NET --> BLOCK[Políticas de privacidade e bloqueio]
    BLOCK --> WEB[Internet]
    CORE --> STORE[Armazenamento por perfil e origem]
    CORE --> VAULT[Cofre de credenciais]
    CORE --> ADAPT[Gestão local de recursos]
    CORE --> EXT[Serviço de extensões isolado]
    CORE --> UPD[Atualizações verificadas]
    COM --> GPU[GPU quando suportada]
    COM --> CPU[Renderização por software]
```

O diagrama é o alvo. Hoje (28/12) o processo confiável é o intermediário fora do AppContainer e todo o navegador, inclusive as páginas, roda num só processo dentro da caixa; renderizadores isolados por site ainda não existem. O processo confiável controla navegação, permissões e ciclo de vida das abas. Renderizadores não devem ter acesso direto aos arquivos, credenciais, dispositivos ou rede privilegiada. IPC deve usar mensagens tipadas, validação de origem, limites e tratamento de falhas. A arquitetura definitiva será aprovada após protótipos e testes, não apenas pelo diagrama.

## Estratégia de reimplementação em Rust

O Chromium será referência de comportamento e compatibilidade, não uma dependência permanente. Traduzir mecanicamente milhões de linhas de C++ não é a estratégia: precisamos implementar contratos web, reutilizar componentes maduros e substituir dependências gradualmente.

| Subsistema | Candidato ou referência | Pontos pendentes |
| --- | --- | --- |
| Motor web | [Servo](https://github.com/servo/servo) | Dependências nativas, integração e compatibilidade |
| Parser HTML | [html5ever](https://github.com/servo/html5ever) | Integração com DOM e parsing incremental |
| CSS | [Stylo](https://github.com/servo/stylo) | Cascata, layout e interoperabilidade |
| JavaScript | [Boa](https://github.com/boa-dev/boa) | DOM bindings, GC, desempenho, ECMAScript e Web APIs |
| WebAssembly | [Wasmtime](https://github.com/bytecodealliance/wasmtime) | Semântica web, segurança e integração com JS |
| Gráficos | [wgpu](https://github.com/gfx-rs/wgpu), [tiny-skia](https://github.com/linebender/tiny-skia) | Backend de software e hardware antigo |
| TLS | [rustls](https://github.com/rustls/rustls) | Auditoria de backend criptográfico e certificados |
| Runtime assíncrono | [Tokio](https://github.com/tokio-rs/tokio) | Limites de concorrência e prioridades |
| Bloqueio | [adblock-rust](https://github.com/brave/adblock-rust) | Licenças, regras, falsos positivos e integração |
| Interface | [Iced](https://github.com/iced-rs/iced) e alternativas nativas | Acessibilidade, composição e GPU antiga |

Essas dependências são candidatas, não escolhas validadas. Servo, por exemplo, utiliza componentes não Rust. O projeto deverá manter inventário de dependências diretas e transitivas, licenças, código nativo, FFI e exceções justificadas. APIs e drivers do sistema operacional não são controlados pelo Nimbo. Rust puro não significa ausência de bugs, uso de `unsafe` ou dependências externas.

## Desempenho adaptativo

O Nimbo Adaptive deverá minimizar continuamente o trabalho e os recursos consumidos, inclusive quando o computador possui capacidade ociosa, sem enviar dados de processos ou aplicativos a servidores. Pressão de memória, atividade e prioridade das abas orientam ajustes adicionais, mas a eficiência não depende de pressão de recursos.

```mermaid
flowchart TD
    A[Pressão de memória CPU ou energia] --> B{Há necessidade de intervenção?}
    B -->|Não| C[Operação normal]
    B -->|Sim| D[Classificar atividades locais]
    D --> E{Áudio chamada download formulário ou aba ativa?}
    E -->|Sim| F[Preservar atividade]
    E -->|Não| G[Limitar tarefas em segundo plano]
    G --> H{Pressão persiste?}
    H -->|Não| I[Manter estado]
    H -->|Sim| J[Congelar aba elegível]
    J --> K{Ainda necessário e recuperação segura?}
    K -->|Sim| L[Descartar e restaurar sob demanda]
    K -->|Não| I
```

Modos previstos: ultra econômico, econômico, equilibrado, desempenho, estação de trabalho e jogos. O padrão será equilibrado, com eficiência permanente em todos os modos; nenhum modo autoriza trabalho desnecessário. O descarte deve ser conservador: conteúdo não salvo, chamadas, áudio e downloads devem ser protegidos, e o usuário poderá fixar exceções. Não se presume que qualquer estado arbitrário de JavaScript seja restaurável após descarte.

### Diretriz transversal de engenharia de desempenho (26/12/2026)

**Estado:** diretriz de engenharia aprovada em 26/12/2026; implementação e ganhos ainda sujeitos a validação. Não alterar a stack ou os contratos existentes apenas para atender esta diretriz.

- Medir antes de otimizar: baseline versionado, hardware/ambiente, dataset, carga, build e configuração reproduzíveis; registrar CPU, memória, throughput e latência p50/p95/p99, além de métricas específicas do componente. Comparar cenários frio/quente e sob carga; distinguir metas de resultados.
- Concorrência não equivale a paralelismo: tarefas de I/O preferencialmente assíncronas e orientadas a eventos; trabalho de CPU em pools reutilizáveis e limitados, dimensionados por núcleos disponíveis, quotas, memória e perfil de carga. Usar filas limitadas, backpressure, cancelamento, deadlines e orçamento por tarefa; evitar polling, thread por requisição e oversubscription. Work stealing e afinidade somente quando medidos; preservar justiça e responsividade.
- Reduzir alocações, cópias e acessos à memória em hot paths: avaliar buffers reutilizáveis, arenas/pools limitados, zero-copy com ownership claro, layout favorável ao cache, processamento incremental e batching com limites. SIMD com detecção de recursos e fallback compatível; aceleração por hardware quando disponível e vantajosa.
- Avaliar LTO/PGO e configurações release quando suportados pelo toolchain; medir tamanho, tempo de build, desempenho e compatibilidade. Otimizações devem preservar correção, isolamento, segurança, privacidade e acessibilidade. Não introduzir dependências, unsafe ou complexidade sem evidência e revisão.
- Gate de aceitação: testes funcionais e concorrentes, carga/soak, pressão de recursos e falhas; comparar baseline e candidato com amostras suficientes e variabilidade explícita; documentar regressões e justificativas. Definir budgets por hot path a partir de dados e bloquear regressões relevantes segundo os limites do projeto. Não declarar melhoria sem evidência.

- Nimbo: manter rede/downloads e eventos de interface assíncronos; limitar pools de CPU para decodificação, parsing e rasterização conforme hardware; priorizar abas visíveis, reduzir atividade de abas ocultas e aplicar suspensão somente com preservação de estado e exceções para mídia, acessibilidade e operações autorizadas.
- Avaliar cache particionado por perfil/contexto, reutilização de buffers dentro de cada fronteira de isolamento, renderização incremental, GPU quando vantajosa e fallback CPU. Não compartilhar dados privados entre perfis nem reduzir sandbox/TLS para ganhar desempenho.
- Comparar árvore completa de processos, RAM privada/residente, CPU ociosa, latência de interação, primeira pintura, carregamento, restauração e downloads, em 1/3/10 abas e sob pressão de memória. Preservar metodologia e resultados já documentados; Rust-first e Servo permanecem como definidos.

## Privacidade e publicidade

| Política | Comportamento pretendido |
| --- | --- |
| Anúncios próprios, patrocinadores e feed de notícias | Proibidos |
| Venda de dados e perfis comerciais | Proibidos |
| Telemetria comportamental | Proibida |
| Relatórios de falhas | Locais por padrão; compartilhamento manual e revisável |
| Cookies e armazenamento | Isolamento por origem e proteção contra rastreamento entre sites |
| Pop-ups e redirecionamentos | Bloqueio de comportamento abusivo; preservação de autenticação legítima |
| Anúncios de terceiros | Filtragem de rede e cosmética ativa por padrão |
| Histórico e favoritos | Locais; sincronização apenas opcional |
| Conexões de manutenção | Documentadas, mínimas, destinadas a atualizações e segurança |

Listas de bloqueio deverão ter licenças compatíveis, atualizações verificadas e mecanismos contra falsos positivos. Nenhum bloqueador pode garantir identificação de todos os anúncios da internet, especialmente conteúdo patrocinado incorporado diretamente ao material editorial ou audiovisual. Sites e buscadores externos também possuem políticas de coleta próprias; o Nimbo não controla todos os dados que o usuário envia voluntariamente a esses serviços.

## Migração e sincronização

A migração de navegador deve ser simples, explícita, não destrutiva e verificável.

```mermaid
flowchart TD
    A[Selecionar navegador e perfil de origem] --> B[Selecionar dados]
    B --> C[Consentimento informado]
    C --> D[Importação por métodos suportados]
    D --> E[Validar integridade e duplicatas]
    E --> F[Relatório de dados importados]
    F --> G[Autenticação assistida quando necessária]
    G --> H[Perfil pronto para uso]
```

Escopo: favoritos, histórico, senhas, configurações compatíveis, abas, grupos, temas, preenchimento automático e extensões suportadas. A importação de senhas deverá exigir autorização e mecanismos suportados pelo navegador de origem ou pelo sistema, sem contornar proteções. Nenhuma cópia de cookies de sessão ou credenciais de terceiros sem autorização e suporte oficial. Contas Google podem exigir novo login; Chrome Sync não é uma API pública garantida para navegadores terceiros. Uma sincronização própria, opcional, com criptografia de ponta a ponta e recuperação de conta documentada, é a alternativa de longo prazo.

## Segurança

Segurança é condição de distribuição, não uma etapa de acabamento. Desde os primeiros protótipos, o projeto deverá manter:

- Modelo de ameaças, separação de privilégios, sandbox e isolamento por site.
- Política de mesma origem, permissões explícitas, proteção de cookies e armazenamento por origem.
- Verificação TLS, tratamento seguro de erros de certificados e proteção de segredos pelo sistema operacional.
- Validação de IPC, limites de memória e concorrência, revisão de `unsafe` e dependências nativas.
- Atualizações assinadas, proteção contra rollback inseguro, inventário de dependências e avisos de vulnerabilidades.
- Fuzzing defensivo em ambientes locais, testes de regressão, auditoria e política de divulgação responsável.

Não utilizar protótipos pré-alpha com sites não confiáveis ou contas pessoais. Navegação pública e armazenamento de credenciais só devem ser habilitados após os controles mínimos serem implementados e verificados. A publicação de uma versão estável exigirá auditoria independente e processo de correções de segurança.

## Compatibilidade

A conformidade com padrões abertos será medida continuamente com [Web Platform Tests](https://github.com/web-platform-tests/wpt), [Test262](https://github.com/tc39/test262) e suítes próprias. A compatibilidade inclui HTML, CSS, DOM, JavaScript, WebAssembly, HTTP, armazenamento, mídia, Canvas, WebGL, acessibilidade e APIs de extensões.

Manifest V3, Chrome Web Store, DRM, codecs licenciados, serviços Google, WebRTC, reprodução de mídia protegida e APIs específicas de plataforma possuem requisitos técnicos ou contratuais independentes. Não são capacidades confirmadas. A compatibilidade será publicada por recurso, suíte e versão, sem declarar equivalência integral antes das evidências.

## Plataformas

| Plataforma | Prioridade |
| --- | --- |
| Windows x64 | Único alvo ativo; versão de Windows e requisitos a validar |
| Linux x64 | Suspenso nesta fase |
| macOS | Suspenso nesta fase |
| Android | Suspenso nesta fase |
| iOS | Suspenso nesta fase |

Perfil de referência inicial: Intel Core i3-2120, 8 GB RAM, SSD e Intel HD 2000. O caminho de renderização por software deverá ser avaliado para GPUs antigas. A distribuição não deve prometer suporte a um Windows fora de manutenção sem uma política de segurança específica.

## Metas e metodologia de desempenho

Os valores abaixo são referências iniciais não medidas, não objetivos finais nem permissões de gasto. Buscar menor consumo total e melhor resposta verificável em qualquer hardware, preservando as garantias do produto. Medir também GPU/VRAM, I/O e rede quando aplicável.

| Cenário | Referência inicial, não medida |
| --- | ---: |
| Navegador em repouso (medido 121 MiB no Linux; no Windows, 95 MiB com uma página simples, memória privada) | Até 100 MiB |
| Cinco abas leves | Até 300 MiB |
| Dez abas leves | Até 500 MiB |
| Vinte abas leves | Até 850 MiB |
| CPU em repouso | Abaixo de 1% |
| Inicialização a frio em SSD | Até 3 s |

O benchmark deverá fixar versão do sistema e dos navegadores, hardware, páginas, estado de cache, extensões, resolução, duração de medição, rede e política de isolamento. Medir toda a árvore de processos, memória privada e residente, CPU, latência de interação, tempo de carregamento, restauração de abas e energia. Publicar resultados com medianas, dispersão e configuração reproduzível. Comparar com Chrome, Helium e outras alternativas em cache frio e quente, com abas ativas e inativas, além de cargas concorrentes como CAD. Usar [Speedometer](https://browserbench.org/Speedometer3.0/) e cenários próprios. As metas poderão ser revistas diante de limitações demonstradas, nunca por redução silenciosa da segurança.

## Estrutura proposta do repositório

```text
Nimbo/
  apps/
    nimbo-desktop/
    nimbo-updater/
  crates/
    nimbo-core/          # processo confiável e navegação
    nimbo-ui/            # interface nativa
    nimbo-tabs/          # ciclo de vida das abas
    nimbo-render/        # integração do motor web
    nimbo-dom/           # documento e bindings
    nimbo-css/           # estilos e cascata
    nimbo-layout/        # geometria e layout
    nimbo-script/        # execução JavaScript
    nimbo-wasm/          # execução WebAssembly
    nimbo-graphics/      # composição GPU e CPU
    nimbo-network/       # rede e políticas
    nimbo-sandbox/       # isolamento de processos
    nimbo-ipc/           # mensagens tipadas
    nimbo-platform/      # integrações de SO
    nimbo-adblock/       # filtros de publicidade
    nimbo-privacy/       # políticas de dados
    nimbo-shield/        # segurança da navegação
    nimbo-adaptive/      # recursos e escalonamento
    nimbo-storage/       # persistência por origem
    nimbo-cache/         # cache e quotas
    nimbo-vault/         # cofre de credenciais
    nimbo-sync/          # sincronização opcional
    nimbo-migration/     # importação autorizada
    nimbo-extensions/    # APIs e permissões
    nimbo-downloads/     # transferências
    nimbo-media/         # multimídia
    nimbo-pdf/           # leitura e impressão
    nimbo-accessibility/ # tecnologias assistivas
    nimbo-devtools/      # ferramentas de desenvolvimento
  assets/                # identidade visual própria
  docs/                  # arquitetura e ADRs
  standards/             # matriz de conformidade
  benchmarks/            # cenários reproduzíveis
  tests/                 # integração e regressão
  security/              # modelo de ameaças e políticas
  Cargo.toml             # workspace experimental criado
```

Esta árvore descreve a organização pretendida; foram criados o workspace, a crate `nimbo-core` e `apps/nimbo-desktop`, que tem workspace próprio.

## Roadmap

**Etapa 1 operacional em andamento:** [inventário e mapeamento dos componentes Chromium](docs/architecture/01-chromium-inventory.md). Esta é a primeira tarefa técnica após a criação do repositório e corresponde à parte de inventário da etapa 0 da tabela abaixo. O núcleo de laboratório foi iniciado na branch dev como preparação para os protótipos. A auditoria de dependências e a captura visual ainda estão pendentes.

| Etapa | Entrega verificável |
| --- | --- |
| 0 | Documentação, inventário funcional do Chrome e auditoria de licenças |
| 1 | Protótipos comparáveis de UI, renderização, JavaScript e backends gráficos |
| 2 | Contratos de IPC, modelo de ameaças, isolamento e arquitetura multiprocessos |
| 3 | Workspace Rust, interface nativa, abas e navegação local de teste |
| 4 | Integração HTML/CSS/DOM/JS, rede e armazenamento com testes de conformidade |
| 5 | Sandbox e controles mínimos validados antes de navegação em sites externos |
| 6 | Bloqueio nativo, privacidade, downloads, histórico, favoritos e sessões |
| 7 | Migração autorizada e cofre, após revisão de segurança específica |
| 8 | Extensões, multimídia, PDF, DevTools e acessibilidade |
| 9 | Nimbo Adaptive, testes de concorrência, consumo e recuperação |
| 10 | Implementação em massa de lacunas de conformidade e regressões |
| 11 | Correções em massa, refinamento visual e otimização comprovada |
| 12 | Auditoria independente, atualização assinada e alpha público condicionado aos gates |
| 13 | Beta, estabilidade, manutenção de segurança e distribuição estável |
| 14 | Expansão multiplataforma (suspensa; fora do escopo ativo) |

Cada etapa deverá ter critérios de aceite, testes automatizados, registro de decisões arquiteturais e evidências reproduzíveis. Nenhuma release deve ser promovida apenas por concluir uma lista de tarefas.

## Instalação e compilação

**Navegador com janela:** ver [apps/nimbo-desktop/README.md](apps/nimbo-desktop/README.md).

**Homologação prática Windows:** [roteiro para Codex / Skydive](docs/architecture/windows-acceptance-handoff.md) e [script local](tools/test_windows_lab.ps1). O roteiro distingue testes executáveis dos bloqueios de implementação para navegação pública; não autoriza lançamento.

**Não existe `Nimbo.exe` neste momento.** O alvo `nimbo-lab` é um programa de terminal experimental, sem acesso à Internet, renderização ou interface gráfica. Para validar o código na branch dev, em um ambiente com Rust 1.85 ou superior, Cargo e toolchain Windows x64 quando aplicável:

```powershell
git clone --branch dev https://github.com/eron233/Nimbo.git
cd Nimbo
cargo test --workspace --locked --offline
cargo run --locked --offline --bin nimbo-lab
cargo build --release --locked --offline --bins
# Windows: abrir a janela experimental
cargo run --release --locked --offline --bin nimbo-desktop
# Windows: teste automatizado dos controles
cargo run --release --locked --offline --bin nimbo-desktop -- --smoke
```

Para preparar o cache das dependências, rode `cargo +1.85.1 fetch --locked`. Os testes e builds de homologação usam o lockfile e executam em modo offline. Os executáveis locais são gerados em `target/release`. A janela é offline, com abas, histórico e documentos sintéticos interpretados por um parser restrito. Exibe texto nativo de referência e documentos com glifos bitmap rasterizados em Rust, calculados por estilos CSS restritos, métricas e layout vertical. Ainda não renderiza HTML/CSS de forma conforme nem abre sites externos. Nenhum binário foi publicado. Futuras releases deverão incluir instruções verificadas, requisitos, checksums, assinatura quando disponível e notas de limitações. Não baixe executáveis de terceiros que se apresentem como versões oficiais.

## Contribuições

As contribuições deverão ser organizadas por issues com escopo, dependências, critérios de aceite e testes. Pull requests devem explicar mudanças, riscos de privacidade, impacto de desempenho e compatibilidade. Decisões importantes devem ser documentadas por ADRs; mudanças de segurança e dependências nativas exigem revisão adicional. Não inclua credenciais, perfis reais, logs privados ou dados pessoais em issues, testes e commits. A política de branches está definida em [AGENTS.md](AGENTS.md): máximo absoluto de três branches remotas, incluindo temporárias; nomes reservados main, dev e validation. A validação de laboratório em Windows/Linux está configurada em [.github/workflows/rust-lab.yml](.github/workflows/rust-lab.yml). Proteções técnicas de branches e divulgação de vulnerabilidades permanecem pendentes.

## Licença e independência

O objetivo é distribuir o projeto gratuitamente e em código aberto. **Licença proposta: MIT OR Apache-2.0 para o código próprio**, sujeita à confirmação do mantenedor e à inclusão dos textos de licença. Até essa inclusão, este README não concede uma licença de software. Dependências e ativos mantêm suas licenças respectivas; componentes copyleft e incompatibilidades devem ser analisados antes de redistribuição.

Nimbo é um projeto independente, sem afiliação, patrocínio ou endosso da Google. Chrome e Chromium são referências técnicas e de experiência, não a identidade do Nimbo. A disponibilidade do nome Nimbo e de eventuais marcas deve ser verificada antes do lançamento comercial ou da distribuição ampla.

---

**Nimbo — Seu navegador. Seus recursos. Seus dados.**

### Roteiros offline de abas pelo terminal

Envie comandos sintéticos, um por linha, para `cargo run --locked --offline --bin nimbo-lab -- --desktop-script`.
Comandos: `new`, `close`, `reopen`, `next`, `prev`, `back`, `forward`, `documents`, `about`.
Use `go nimbo://documents`, `go nimbo://about` ou `go nimbo://newtab` para mudar a página da aba atual;
`new` abre outra aba. O destino deve corresponder exatamente a um desses três endereços após
a remoção dos espaços externos da linha. Destinos desconhecidos invalidam todo o roteiro antes da execução.
A saída registra número de abas, seleção (a partir de 1), ID e endereço interno.
O modo usa o mesmo modelo da janela, sem abrir sites, instalar dependências ou acessar perfis.
O comando `history` exibe apenas páginas confirmadas da aba atual em memória. O asterisco indica
a página selecionada; consultar não muda o cursor nem salva dados. Na janela experimental,
**History** abre uma prévia de até cinco entradas ao redor da página atual.
Com o painel aberto, **Clear tab history** limpa apenas as outras entradas da aba atual.
No terminal, `clear-history` remove as entradas de Voltar e Avançar da aba atual, mas mantém
a página aberta, os favoritos e as demais abas. Não limpa dados do Chrome nem arquivos em disco.
O teste de processo não comprova teclado na janela gráfica.
Na janela experimental, os mesmos três endereços podem ser digitados na barra e enviados pelo botão **Go** ou com Enter no campo.
A navegação é na aba atual; outros endereços não abrem nada. O smoke de janela oculta exercita a
mensagem do botão, eventos de tecla sintéticos e os controles, não foco real, digitação física ou desempenho.


Favoritos de laboratório pelo terminal: `mark` marca a página atual, `list-marks` mostra os favoritos,
`open-mark <endereço>` abre um favorito na aba atual e `unmark <endereço>` o remove.
Só as três páginas internas são aceitas. Abrir um favorito ausente não navega.
As abas compartilham a lista durante a execução; nada é salvo em disco nem importado.
Na janela experimental, **Add favorite** e **Remove favorite** alteram a lista da sessão.
Os botões da faixa só abrem páginas que estão marcadas.

### Medição de tempo do laboratório de terminal

Compile com `cargo build --release --locked --offline --bin nimbo-lab` e rode
`python tools/bench_desktop_script.py target/release/nimbo-lab` (no Windows, use `nimbo-lab.exe`).
O roteiro verifica todas as linhas de saída em 1, 10 e 30 abas sintéticas antes de aceitar cada amostra.
São 30 amostras e três aquecimentos por cenário. O tempo inclui processo, comandos e saída:
não mede primeira pintura, memória ou desempenho gráfico no Windows de referência.
Use somente um executável Release que você compilou de uma revisão conhecida.

### Revisão estática da configuração Windows do Chromium

`python tools/inventory_gn_scripts.py CAMINHO_DO_CHROMIUM` lê seis arquivos do commit fixado
e lista chamadas candidatas a `exec_script` por arquivo/linha. Não segue imports, não avalia
condições, não executa GN nem os scripts e não comprova dependências efetivas do Windows.
Argumentos que não são literais diretos aparecem como desconhecidos.
