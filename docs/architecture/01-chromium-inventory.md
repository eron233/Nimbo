# Etapa 1 — Inventário técnico do Chromium

**Estado:** iniciada em 2026-12-19; levantamento de alto nível, ainda não exaustivo.  
**Objetivo:** decompor a experiência Chrome em responsabilidades, dependências, interfaces observáveis e critérios de paridade para uma reimplementação Rust. O mapa não significa que código tenha sido portado, nem que todas as pastas tenham sido inspecionadas.  
**Escopo inicial:** Windows x64; hardware de referência com Intel HD 2000, i3-2120 e 8 GB de RAM.

## 1. Método e fontes

O Chrome distribuído pelo Google e o Chromium de código aberto não são equivalentes: recursos proprietários, serviços remotos, marca e distribuição exigem tratamento separado. Estudar comportamento e padrões abertos, inventariar licenças antes de reutilizar código e criar ativos originais.

Fontes primárias consultadas em 2026-12-19:
- [S1: árvore de código Chromium](https://chromium.googlesource.com/chromium/src/+/main/docs/source_tree_overview.md)
- [S2: arquitetura multiprocessos](https://www.chromium.org/developers/design-documents/multi-process-architecture/)
- [S3: API Content](https://chromium.googlesource.com/chromium/src/+/main/content/public/README.md)
- [S4: modelo de processos e isolamento](https://chromium.googlesource.com/chromium/src/+/main/docs/process_model_and_site_isolation.md)
- [S5: ciclo de navegação](https://chromium.googlesource.com/chromium/src/+/main/docs/navigation.md)
- [S6: serviço de rede](https://chromium.googlesource.com/chromium/src/+/main/services/network/README.md)
- [S7: benchmark de memória](https://chromium.googlesource.com/chromium/src/+/main/docs/memory-infra/memory_benchmarks.md)
- [S8: gerenciador de senhas](https://chromium.googlesource.com/chromium/src/+/main/components/password_manager/)
- [S9: Servo/SpiderMonkey](https://github.com/servo/servo/wiki/Servo-and-SpiderMonkey-Report)
- [S10: segurança Chromium](https://chromium.googlesource.com/chromium/src/+/main/docs/security/security_md_guidelines.md)

As referências acima são pontos de entrada; a árvore main é mutável. Antes do inventário em nível de arquivo, fixar commit upstream, obter DEPS e árvore de build, registrar plataforma e flags de compilação. Não confundir dependência de compilação, runtime, ferramenta de teste e serviço externo.

## 2. Mapa inicial de componentes

Legenda: **R** reimplementar comportamento; **A** avaliar dependência Rust; **O** preservar capacidade através de API oficial/serviço opcional; **X** excluir mecanismo do produto. Prioridade P0: fundação ou segurança; P1: paridade cotidiana; P2: paridade avançada. Todos os módulos ainda são planejados. Caminhos são entradas de investigação, não uma lista de todos os arquivos que implementam o recurso.

| ID | Área Chromium a investigar | Responsabilidade | Nimbo proposto | Estratégia | Prioridade |
|---|---|---|---|---|---|
| C01 | chrome/browser, chrome/app | ciclo de vida, janelas e integração | nimbo-core | R | P0 |
| C02 | content/browser, content/public | navegação, frames, coordenação do motor | nimbo-core, nimbo-tabs | R | P0 |
| C03 | content/renderer | processo de renderização | nimbo-render | R/A | P0 |
| C04 | ui/views, ui/base, chrome/browser/ui | widgets, omnibox, menus, abas | nimbo-ui | R/A | P0 |
| C05 | third_party/blink/renderer/core | HTML, DOM, eventos, layout | nimbo-dom, nimbo-layout | A/R | P0 |
| C06 | third_party/blink/renderer/platform | fontes, temporização e abstrações | nimbo-platform | A/R | P0 |
| C07 | v8 | ECMAScript, GC, integração DOM | nimbo-script | A/R | P0 |
| C08 | v8 (Wasm) | WebAssembly e integração JS | nimbo-wasm | A/R | P1 |
| C09 | cc, components/viz, gpu | composição e superfícies | nimbo-graphics | A/R | P0 |
| C10 | skia, third_party/skia | rasterização, geometria e imagens | nimbo-graphics | A/R | P0 |
| C11 | net, services/network | HTTP, DNS, TLS, cookies, proxy | nimbo-network | A/R | P0 |
| C12 | url | parsing e normalização WHATWG URL | nimbo-network | A | P0 |
| C13 | mojo, ipc | mensagens interprocessos | nimbo-ipc | R/A | P0 |
| C14 | sandbox | restrições de processos | nimbo-sandbox | R/O | P0 |
| C15 | content/browser, storage | fronteiras de origem e armazenamento | nimbo-storage | R/A | P0 |
| C16 | components/permissions | permissões de dispositivos e sites | nimbo-privacy | R | P0 |
| C17 | components/content_settings | políticas de conteúdo por site | nimbo-privacy | R | P0 |
| C18 | chrome/browser/profiles | perfis locais e isolamento | nimbo-storage | R | P1 |
| C19 | components/prefs, chrome/browser/prefs | preferências e migração de esquema | nimbo-storage | R | P1 |
| C20 | components/history | histórico local | nimbo-storage | R | P1 |
| C21 | components/bookmarks | favoritos e organização | nimbo-storage | R | P1 |
| C22 | components/sessions | recuperação de abas e janelas | nimbo-tabs | R | P1 |
| C23 | components/download | fila, progresso e downloads | nimbo-downloads | R | P1 |
| C24 | components/password_manager | cofre e preenchimento de senhas | nimbo-vault | R/O | P1 |
| C25 | components/autofill | preenchimento de formulários | nimbo-vault | R | P1 |
| C26 | chrome/browser/importer, components/user_data_importer | migração de navegador | nimbo-migration | R/O | P1 |
| C27 | components/sync, chrome/browser/sync | sincronização optativa | nimbo-sync | R/O | P2 |
| C28 | extensions, chrome/browser/extensions | extensões, permissões e lifecycle | nimbo-extensions | R | P2 |
| C29 | chrome/browser/ui/webui | configurações e páginas internas | nimbo-ui | R | P1 |
| C30 | media, services/audio | reprodução e dispositivos | nimbo-media | A/O | P1 |
| C31 | third_party/webrtc | chamadas, transmissão e mídia | nimbo-media | A/O | P2 |
| C32 | pdf, third_party/pdfium | visualização PDF | nimbo-pdf | A | P1 |
| C33 | printing | impressão e visualização | nimbo-platform | R/O | P1 |
| C34 | ui/accessibility | árvore de acessibilidade | nimbo-accessibility | R/O | P0 |
| C35 | third_party/devtools-frontend, content/browser/devtools | inspetor, console, depuração | nimbo-devtools | R | P2 |
| C36 | components/performance_manager | estados e orçamento de recursos | nimbo-adaptive | R | P1 |
| C37 | components/safe_browsing | proteção contra sites e downloads perigosos | nimbo-shield | R/O | P0 |
| C38 | chrome/updater, components/update_client | atualização e integridade | nimbo-updater | R/O | P0 para distribuição |
| C39 | components/metrics, chrome/browser/metrics | métricas e telemetria | diagnóstico local | X para envio comportamental | P0 |
| C40 | components/ukm | métricas vinculadas à navegação | nenhum | X | P0 |
| C41 | componentes e serviços de publicidade e mensuração | personalização e atribuição publicitária | nimbo-adblock / nimbo-privacy | X para publicidade e perfil; R para proteção | P0 |
| C42 | chrome/browser/signin, components/signin | identidade e integrações de conta | perfis locais + login web normal | O; sem conta obrigatória | P1 |
| C43 | base, build, tools | utilitários, build e automação | Cargo workspace / ferramentas Rust | A/R | P0 |
| C44 | third_party, DEPS, BUILD.gn | dependências e cadeia de suprimentos | inventário e SBOM | R | P0 |
| C45 | third_party/blink/web_tests, testing | conformidade e regressão | standards, tests | A/R | P0 |
| C46 | device, services/device | dispositivos, sensores, WebUSB etc. | nimbo-platform | R/O | P2 |
| C47 | components/omnibox | pesquisa e sugestões | nimbo-ui | R | P1 |
| C48 | components/policy | políticas administrativas | nimbo-core | R | P2 |
| C49 | components/translate | tradução solicitada pelo usuário | integração opcional | O | P2 |
| C50 | components/crash, third_party/crashpad | recuperação e diagnóstico | nimbo-core | R/A; local por padrão | P1 |

## 3. Dependências conceituais e fronteiras

O diagrama é uma proposta Nimbo, não a árvore real de dependências de build do Chromium.

```mermaid
flowchart TD
    UI[Interface nativa] --> B[Controlador do navegador]
    B --> T[Abas e navegação]
    B --> P[Políticas e permissões]
    B --> A[Adaptive]
    B --> V[Cofre e perfis]
    T --> S[Supervisor de processos]
    S --> R[Renderizador isolado]
    R --> D[DOM e HTML]
    R --> L[CSS e layout]
    R --> J[JavaScript e Wasm]
    D --> L
    J --> D
    L --> G[Compositor]
    G --> H[GPU ou software]
    R --> I[IPC autorizado]
    I --> N[Serviço de rede]
    N --> F[Política de filtragem]
    F --> W[Web]
    I --> K[Armazenamento particionado]
    P --> I
    P --> F
    A --> S
    A --> N
```

O processo controlador é responsável pela decisão de navegação, seleção do contexto de segurança e privilégios. Renderizadores não recebem acesso irrestrito ao cofre, arquivos, dispositivos ou rede. A composição de uma página pode envolver frames de vários contextos; aba não é sinônimo de processo. O isolamento deve preservar fronteiras de sites/origens conforme modelo de segurança revisado. Não reduzir isolamento para economizar memória.

## 4. Fluxo observável de navegação

```mermaid
flowchart TD
    A[Entrada na omnibox] --> B[Interpretar URL ou pesquisa]
    B --> C{Esquema e política permitem?}
    C -->|Não| X[Exibir aviso]
    C -->|Sim| D[Solicitar navegação ao controlador]
    D --> E{Documento anterior pode ser encerrado?}
    E -->|Não| Y[Cancelar ou pedir confirmação]
    E -->|Sim| F[Selecionar contexto de rede]
    F --> G[Aplicar filtragem e permissões]
    G --> H[Resolver e obter resposta]
    H --> I{Resposta válida para navegação?}
    I -->|Não| X
    I -->|Sim| J[Selecionar contexto de renderização]
    J --> K[Confirmar documento e origem]
    K --> L[Processar HTML CSS JS]
    L --> M[Layout pintura composição]
    M --> N[Exibir e atualizar histórico]
```

Cada navegação deve considerar redirecionamentos, cancelamento, navegação sem troca de documento, histórico, restauração, falhas TLS e permissões. O diagrama simplifica caminhos assíncronos; detalhes de protocolo serão especificados na fase de contratos, sem reutilização automática de credenciais ou sessões.

## 5. Mapeamento inicial de candidatos Rust

| Subsistema | Candidato a investigar | Lacuna que impede aprovação |
|---|---|---|
| UI | iced, winit | fidelidade visual, IME, UI Automation, DPI, software |
| Motor HTML/CSS | Servo, html5ever, Stylo | integrar DOM/layout/event loop; Servo não é automaticamente Rust puro |
| JavaScript | Boa | Test262, integração DOM, GC, desempenho, segurança e APIs web |
| Wasm | Wasmtime | semântica JS/Wasm, sandbox e tamanho |
| Gráficos | tiny-skia, wgpu | suporte real a hardware legado; fallback CPU e composição |
| Rede | rustls, Tokio, hyper | HTTP/2/3, DNS, proxy, certificados, políticas web |
| URL | rust-url | conformidade WHATWG e tratamento de casos especiais |
| Filtragem | adblock-rust | cobertura, falso positivo e consumo de memória |
| Armazenamento | alternativas Rust a avaliar | durabilidade, migração, quotas, atomicidade e criptografia |
| Cofre | APIs de proteção do Windows, bibliotecas auditadas | consentimento, modelo de ameaças e recuperação |
| Multimídia | candidatos Rust e APIs do SO | codecs, licenças, DRM, latência, compatibilidade |

Os nomes são hipóteses de engenharia, não dependências aprovadas. Para cada candidato: fixar versão/commit, licença, dependências transitivas nativas, plataformas, manutenção, testes, benchmarks, CVEs e plano de substituição. Servo depende de SpiderMonkey (C++) conforme S9; trocar o motor JS exige resolver integração profunda, não apenas trocar uma crate. O objetivo de Rust puro é de longo prazo e não autoriza remover segurança.

## 6. Separação de funcionalidades e dados

**Preservar:** navegação, perfis locais, favoritos, senhas autorizadas, downloads, histórico, sessões próprias, acessibilidade, permissões, segurança de transporte, atualização, ferramentas de desenvolvimento.

**Redesenhar:** sincronização opcional criptografada, diagnósticos locais, proteção contra sites maliciosos, mecanismos de atualização, pesquisa e sugestões sob controle do usuário.

**Não implementar:** inserção de anúncios, perfil comercial de usuários, telemetria comportamental enviada ao mantenedor, identificador publicitário, venda de dados, patrocínios disfarçados na interface.

**Limites de paridade:** serviços privados Google, Chrome Sync, DRM, codecs proprietários e loja de extensões não podem ser presumidos disponíveis. Autenticação web normal não equivale a integração com o perfil Chrome. Migração usa métodos suportados e autorização explícita; não contorna proteções de credenciais. Bloquear anúncios por padrão, sem quebrar propositalmente login, pagamento, pop-ups solicitados ou conteúdo acessível; documentar limitações.

## 7. Plano de verificação

| ID | Evidência futura exigida |
|---|---|
| V01 | SHA upstream fixo, lista de diretórios e módulos confirmada |
| V02 | Grafo de dependências diretas e transitivas, build vs runtime, licenças |
| V03 | Inventário de telas, ações, atalhos, estados e acessibilidade |
| V04 | Inventário de APIs web e resultados de WPT e Test262 |
| V05 | Modelo de ameaças, isolamento e testes negativos de fronteiras |
| V06 | Prova de compatibilidade gráfica por software no hardware alvo |
| V07 | Benchmarks de todos os processos, CPU, latência e concorrência com CAD |
| V08 | Matriz de bloqueio e regressões de sites |
| V09 | Migração com perfis sintéticos, integridade e relatório de lacunas |
| V10 | Inventário de egressos de rede, comprovação de ausência de telemetria comportamental |
| V11 | Rastreabilidade entre componentes e módulos Rust com testes |
| V12 | Revisão de marca, licenças e distribuição |

## 8. Backlog da etapa 1

- [x] Registrar fontes primárias e fronteiras gerais.
- [x] Classificar 50 áreas de investigação e mapear destinos propostos.
- [x] Definir fluxos conceituais de dependências e navegação.
- [x] Separar capacidades úteis de mecanismos excluídos.
- [x] Fixar commit Chromium e consultar árvore raiz e DEPS desse commit (seção 9).
- [x] Obter a árvore recursiva integral e o checkout dos arquivos versionados do repositório principal na revisão fixada (§31–32). DEPS/checkout de repositórios externos ainda não comprovados; fazem parte do grafo por alvo abaixo.
- [x] Iniciar verificação de caminhos e referências em nove manifestos BUILD.gn (seção 9).
- [ ] Verificar todos os caminhos, subdividir por alvo e resolver dependências efetivas.
- [x] Registrar contratos observáveis de cinco interfaces públicas selecionadas (seção 9).
- [x] Expandir o mapa de APIs, eventos e responsabilidades em nível de arquivo para C01–C50 (seções 41–42: um ponto de fonte fixado, uma responsabilidade e uma lacuna/prova por ID).
- [ ] Inventariar superfícies visuais e casos de uso em instalação de referência.
- [ ] Auditar licenças e dependências transitivas; registrar evidências.
- [ ] Identificar gargalos mediante benchmarks reproduzíveis, não por suposição.
- [x] Consolidar a matriz C01–C50 de evidências e lacunas do Nimbo na revisão auditada (seção 30).
- [ ] Revisar a matriz final contra o grafo Chromium completo, as licenças e as provas da instalação de referência.

**Conclusão parcial:** 10 de 15 itens. O índice de arquivo cobre C01–C50 (seções 41–42); não equivale ao grafo resolvido, auditoria completa ou evidência de execução. O checkout integral do repositório principal foi comprovado (§32), assim como testes locais do laboratório (§30). Isso não equivale a materializar dependências externas, gerar o grafo de build ou validar distribuição, interface visível e desempenho no Windows de referência (§33–34). A etapa 2 continua não iniciada.

## 9. Evidência do código upstream: revisão fixada (segunda rodada)

Referência de pesquisa: [Chromium 2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8](https://github.com/chromium/chromium/commit/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8), posição upstream #1778578. O commit foi registrado em 2026-12-20 01:22:55 UTC (19/12 às 22:22:55 no horário de Brasília). Esta é uma revisão de desenvolvimento para análise, não uma versão estável recomendada para distribuição. A árvore raiz possui SHA `5fc526ef1d8366e43bc9fbb01c685d43e8a1b2e6`, 95 entradas e não está truncada. Foi consultada a árvore imediata de chrome, content, components, services, ui, third_party, net, media, gpu e storage; também foram consultadas 11 listagens de diretórios mais específicos. Não houve checkout recursivo integral.

### 9.1. Dependências externas confirmadas no DEPS

Fonte: [DEPS fixado](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS), blob `6d0672d2c2aa5d6eff02d271168ac4e0bc7d74fa`, 4.958 linhas retornadas. A existência de um checkout externo não implica que todos os seus alvos sejam utilizados em um build Windows.

| Dependência | Revisão encontrada | Capacidade que precisamos preservar | Avaliação Nimbo |
|---|---|---|---|
| V8 | 8834c1c4e0b15b18f98500535af3a4026023b206 | JavaScript, Wasm e integração com DOM | Boa + avaliação de runtime e integração |
| Skia | 24511a380566c5f3825552f27a84723102814803 | Rasterização e gráficos | tiny-skia e pipeline de composição próprios |
| ANGLE | b8bf89707a24473f414051bf05af884ea788d2dc | Compatibilidade de APIs gráficas | Backend adaptativo; não presumir suporte em Intel HD 2000 |
| Dawn | 2e79a7bb33eec060d697b703d3cdf7b2d465efda | WebGPU | Avaliar wgpu e conformidade; desabilitar capacidade não suportada |
| PDFium | 2be387ab2df44893ceeafda0a692c20c48bad941 | PDF | Avaliar parser/renderizador Rust com limites de recursos |
| BoringSSL | f825229291043d674fffa6bad2086ebdc2a0b936 | TLS e criptografia | rustls e provedor criptográfico auditado |
| WebRTC | b9d8abadc582c0e2980fff664ab24fd3f1781625 | Chamadas e mídia em tempo real | Avaliar stack Rust e integração com dispositivos |
| ICU | d3c612f4414600bd06a68db89944df130b5bc248 | Unicode, idiomas e internacionalização | Avaliar ICU4X e lacunas de Intl |
| FFmpeg | Referência ffmpeg_revision confirmada; valor não extraído nesta rodada | Mídia e codecs | Avaliar por codec, licença, CPU e APIs do SO |

Cada revisão é uma referência upstream, não uma versão de crate aprovada. Licenças e dependências transitivas ainda não foram auditadas.

### 9.2. Grafo parcial extraído de arquivos BUILD.gn

Foram lidos nove manifestos GN na revisão fixada. As relações abaixo são referências textuais encontradas nos manifestos (podem estar em alvos distintos, condicionais ou de teste); **não constituem o grafo GN resolvido para Windows**. Para reproduzir: fazer checkout da revisão e DEPS; registrar argumentos GN, plataforma e toolchain; gerar saída de build; extrair alvos e arestas por configuração e separar build, runtime e testes. Não copiar automaticamente todas as dependências para o Nimbo.

| Manifesto | Alvos / referências relevantes observados | Nimbo |
|---|---|---|
| [content/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/BUILD.gn) | content; referências public/browser, public/renderer, sandbox, mojo | core, IPC e supervisão |
| [content/browser/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/BUILD.gn) | browser; cc, V8, Blink public/common, URL; alvos Rust de fontes e IDs | core e tabs |
| [content/renderer/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/renderer/BUILD.gn) | referências cc, viz, IPC, descarte de memória e métricas | render e graphics; excluir métricas comportamentais |
| [services/network/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/services/network/BUILD.gn) | network_service; net, crypto, mojo, cookie_config, content_settings | network, adblock e políticas |
| [ui/views/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/views/BUILD.gn) | views; acessibilidade, clipboard, drag/drop, display, Skia, ICU, temas | UI, platform, accessibility |
| [components/performance_manager/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/performance_manager/BUILD.gn) | performance_manager; scenario_api, memory_pressure, prefs, content public, métricas | adaptive local, sem transmissão comportamental |
| [third_party/blink/renderer/core/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/core/BUILD.gn) | core; platform, bindings V8, network, ICU, Skia, XML, acessibilidade | DOM, CSS, layout, script e gráficos |
| [net/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/net/BUILD.gn) | net; DNS, QUIC, crypto, SQL; alvos Rust de decodificação | network e cache |
| [chrome/browser/importer/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/importer/BUILD.gn) | importer, impl; user_data_importer/common | migration consentida |

```mermaid
flowchart LR
  C[content manifest] --> PB[public browser]
  C --> PR[public renderer]
  C --> S[sandbox]
  B[content browser manifest] --> CC[cc]
  B --> V[V8]
  B --> BL[Blink public]
  R[content renderer manifest] --> CC
  R --> VI[viz]
  R --> I[IPC]
  N[network service manifest] --> NET[net]
  N --> M[Mojo]
  N --> CR[crypto]
  UI[views manifest] --> SK[Skia]
  UI --> AX[accessibility]
  UI --> ICU[ICU]
  CORE[Blink core manifest] --> V
  CORE --> SK
  CORE --> ICU
  CORE --> NAPI[network public APIs]
  P[performance manager manifest] --> PB
  IMP[importer manifest] --> UD[user data importer common]
```

O diagrama expressa somente referências observadas nos manifestos selecionados; não pressupõe dependência direta entre todos os binários. O grafo anterior na seção 3 permanece a proposta de arquitetura independente do Nimbo.

### 9.3. Arquivos e interfaces observáveis selecionados

Os caminhos de headers, interfaces e implementação abaixo foram encontrados nas listagens fixadas; as declarações identificadas foram lidas nos respectivos headers/Mojom. Os arquivos de implementação .cc listados não foram analisados integralmente.

| Referência upstream | Contrato observado / responsabilidade a investigar | Critério Nimbo |
|---|---|---|
| [content/public/browser/web_contents.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/public/browser/web_contents.h) | GetController, GetURL, GetVisibleURL, GetLastCommittedURL | Separar endereço apresentado e documento confirmado; histórico independente da edição da omnibox |
| [content/public/browser/navigation_handle.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/public/browser/navigation_handle.h) | GetURL, HasCommitted, IsInPrimaryMainFrame | Rastrear navegação e escopo de frame; não registrar navegação cancelada como concluída |
| [content/public/browser/web_contents_observer.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/public/browser/web_contents_observer.h) | DidStartNavigation, DidRedirectNavigation, DidFinishNavigation, PrimaryPageChanged, WebContentsDestroyed | Contratos de eventos e limpeza quando uma aba é encerrada |
| content/browser/renderer_host/navigation_request.{cc,h} | Localização confirmada; implementação a estudar | Ciclo de vida, cancelamento e erro |
| content/browser/renderer_host/navigation_controller_impl.{cc,h} | Localização confirmada; implementação a estudar | Voltar, avançar, atualizar e restaurar histórico |
| content/browser/renderer_host/render_frame_host_impl.{cc,h} | Localização confirmada; implementação a estudar | Representação de frames e ciclo de vida |
| content/browser/renderer_host/render_process_host_impl.{cc,h} | Localização confirmada; implementação a estudar | Supervisão e recuperação de processos |
| [services/network/public/mojom/url_loader_factory.mojom](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/services/network/public/mojom/url_loader_factory.mojom) | CreateLoaderAndStart, Clone | Serviço de requisições com contexto autorizado |
| [services/network/public/mojom/url_loader.mojom](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/services/network/public/mojom/url_loader.mojom) | FollowRedirect, SetPriority; OnReceiveResponse, OnReceiveRedirect, OnComplete | Eventos de rede, prioridade, redirecionamento e conclusão |
| services/network/network_context.{cc,h} | Localização confirmada; implementação a estudar | Contexto de rede e separação de dados |
| services/network/network_service.{cc,h} | Localização confirmada; implementação a estudar | Ciclo de vida de serviço de rede |
| services/network/url_loader_factory.{cc,h} | Localização confirmada; implementação a estudar | Criação de requisições |
| services/network/url_loader.{cc,h} | Localização confirmada; implementação a estudar | Fluxo de requisição e resposta |
| [components/user_data_importer/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/user_data_importer/README.md) | Importação de dados externos, incluindo histórico e favoritos | Assistente de migração explícita, sem contornar proteções |

A raiz components/user_data_importer não contém BUILD.gn nesta revisão; os subdiretórios common, content, ios, mojom e utility foram encontrados. Corrigimos a entrada C26 para refletir a divisão com chrome/browser/importer. A árvore de chrome/browser/ui/views também confirma diretórios de menus, bookmarks, location_bar, omnibox, download, passwords, permissions e performance_controls. O inventário de telas ainda requer captura e testes observáveis da interface real.

### 9.4. Rust já encontrado no Chromium

O manifesto content/browser declara alvos Rust para nomes de fontes e tipos de IDs, incluindo dependências font_types, read_fonts e skrifa; a existência desses alvos não demonstra independência de C++. O manifesto net declara bibliotecas Rust para decodificação HTTP chunked, Brotli e parsing de extensões WebSocket. Blink core declara um alvo xml_ffi em Rust. A árvore contém third_party/rust. Esses são candidatos de investigação, não instrução para copiar componentes nem prova de uso de todos eles no build Windows.

### 9.5. Contratos funcionais propostos para a primeira implementação

| ID | Contrato | Aceite preliminar |
|---|---|---|
| N01 | Estado de aba separado da janela | Abrir/fechar/alternar abas sem perder estado das demais |
| N02 | Ciclo de navegação por eventos | Inicio, redirect, confirmação, conclusão ou cancelamento com identidade própria |
| N03 | Histórico por sessão | Voltar/avançar e restaurar entradas confirmadas sem registrar cancelamentos |
| N04 | Serviço de rede intermediado | Políticas de permissão e filtragem aplicadas antes de carregamentos autorizados |
| N05 | Compositor independente | Interface utilizável mesmo com fallback por software |
| N06 | Dados separados por perfil e contexto | Testes sintéticos verificam ausência de mistura de dados |
| N07 | Adaptive local | Proteger áudio, formulários, downloads e aba ativa ao economizar recursos |
| N08 | Migração consentida | Relatório por categoria de dados e indicação explícita das contas que requerem autenticação |

Não são APIs finais, resultados de teste nem funcionalidades implementadas. A segurança de fronteiras, o modelo de processos e a semântica dos eventos serão revisados antes de implementação pública.

### 9.6. Status de evidências após a segunda rodada

- Revisão upstream fixada: concluído.
- Árvore raiz e dez subárvores imediatas: consultadas sem truncamento.
- Onze diretórios específicos: listados.
- DEPS: lido; oito revisões externas registradas e referência ao FFmpeg confirmada.
- Nove manifestos GN: lidos; grafo parcial de referências documentado.
- Cinco arquivos de interfaces públicas (três headers e dois Mojom): lidos; contratos observáveis registrados.
- README do importador: lido e caminho C26 corrigido.
- Pendente: checkout integral e grafo GN efetivo por configuração; cobertura dos demais 50 subsistemas; leitura das implementações, inventário visual, auditoria de licenças, benchmarks e validação final.

**Conclusão da rodada:** a etapa 1 avançou de um mapa conceitual para um inventário parcial rastreável a uma revisão real do código upstream. Nenhum código Chromium foi copiado para o Nimbo. Não há build ou executável ainda.

## 10. Terceira rodada — renderização, JavaScript, recursos e interface

**Escopo:** aprofundamento dos quatro pilares prioritários, na mesma revisão fixada na seção 9. Nesta rodada foram obtidas 12 novas listagens de diretório e lidos 12 arquivos upstream (8 READMEs, 1 manifesto GN e 3 headers). A leitura confirma responsabilidades e interfaces selecionadas, não equivalência funcional nem portabilidade automática.

### 10.1. Renderização: decomposição do caminho crítico

| ID | Evidência upstream | Responsabilidade | Destino proposto |
|---|---|---|---|
| R01 | [third_party/blink/renderer/core/dom/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/core/dom/README.md) | Árvore DOM e relacionamentos entre nós | nimbo-dom |
| R02 | third_party/blink/renderer/core/html/parser (99 entradas; html_document_parser.h, html_tokenizer.h) | Tokenização e construção do documento | nimbo-dom / parser |
| R03 | [third_party/blink/renderer/core/css/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/core/css/README.md) | Estilo computado e invalidação | nimbo-css |
| R04 | [third_party/blink/renderer/core/layout/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/core/layout/README.md) | Ciclo de layout, geometria e objetos de layout | nimbo-layout |
| R05 | core/layout/{flex,grid,inline,table,svg,forms,mathml} (diretórios confirmados) | Algoritmos de layout especializados | nimbo-layout |
| R06 | [third_party/blink/renderer/core/paint/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/core/paint/README.md) | Transformação de objetos de layout em representação para o compositor | nimbo-graphics / paint |
| R07 | [cc/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/cc/README.md) | Commit de estado, rasterização, composição e agendamento | nimbo-graphics / compositor |
| R08 | cc/{layers,raster,tiles,trees,scheduler,paint} (diretórios confirmados) | Organização de recursos e quadros | nimbo-graphics |
| R09 | core/dom/events; core/paint/compositing (diretórios confirmados) | Eventos e composição; detalhes pendentes | nimbo-dom / graphics |

O DOM é a representação observável do documento; a árvore de layout representa geometria, e as estruturas de pintura representam instruções visuais. Não são estruturas intercambiáveis. O compositor upstream mantém um estado pendente e um estado ativo, permitindo exibir o quadro anterior durante a preparação do seguinte. Nimbo deverá preservar resultados visuais e responsividade, sem exigir uma cópia literal dessa implementação.

```mermaid
flowchart TD
    HTML[Bytes HTML] --> TOK[Tokenização incremental]
    TOK --> DOM[DOM]
    CSS[Folhas de estilo] --> STYLE[Estilo computado]
    DOM --> STYLE
    JS[JavaScript e eventos] --> DOM
    JS --> STYLE
    STYLE --> L[Layout e fragmentos]
    L --> P[Lista de pintura]
    P --> C[Compositor]
    C --> GPU[Backend GPU quando suportado]
    C --> CPU[Backend software]
    GPU --> F[Quadro visível]
    CPU --> F
    INPUT[Entrada e viewport] --> JS
    INPUT --> L
```

Decisões de projeto, ainda não implementadas:

| Contrato | Requisito | Teste de aceitação |
|---|---|---|
| DOM | Identidade estável de objetos, mutações, ordem dos filhos, eventos e Shadow DOM conforme padrões | WPT por categoria e testes de mutação |
| Estilo | Cascata, especificidade, herança, variáveis e invalidação | Fixtures com valores computados esperados |
| Layout | Blocos, inline, flex, grid, tabelas e escrita bidirecional | WPT e referências visuais com fontes e DPI controlados |
| Pintura | Ordem de empilhamento, recorte, transparência e transformação | Imagens de referência e tolerâncias justificadas |
| Composição | Quadros coerentes, rolagem e resposta a entrada sem bloquear desnecessariamente o controlador | Medição de latência e regressões visuais |
| Software | Interface legível e operável sem GPU moderna | Execução real em máquina legada; sem anunciar WebGL/WebGPU não disponíveis |

As primeiras provas de conceito devem medir invalidação incremental versus reconstrução total com o mesmo conteúdo. Estratégias como compactação de estruturas, reutilização de buffers e rasterização parcial só serão adotadas após medição e revisão de corretude.

### 10.2. JavaScript: o motor não equivale às APIs da Web

Referências:
- [third_party/blink/renderer/bindings/core/v8/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/bindings/core/v8/BUILD.gn) declara fontes geradas de interfaces, dicionários, callbacks, namespaces, uniões e outros tipos, além de dependência de V8.
- [third_party/blink/renderer/bindings/core/v8/v8_script_runner.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/bindings/core/v8/v8_script_runner.h) contém declarações de CompileScript, RunCompiledScript, CallFunction e EvaluateModule.
- O diretório bindings/core/v8 (203 entradas) contém também script_controller.h e uma área de serialização. A análise de implementação desses arquivos permanece pendente.

Separar cinco níveis que precisam cooperar:

| Camada | Responsabilidade | Estratégia Nimbo | Validação |
|---|---|---|---|
| ECMAScript | Sintaxe, semântica, objetos e execução | Boa como hipótese inicial | Test262, com relatório de testes não suportados |
| Integração DOM | Interfaces Web IDL e conversões JS/Rust | Gerar bindings a partir de definições revisadas; contratos próprios | WPT IDL, DOM e eventos |
| Event loop | Tarefas, microtarefas, timers e coordenação com renderização | Integrar com agendador de documento | Ordenação, cancelamento e responsividade |
| Memória | Ciclo de vida de objetos JS e DOM, coleta e referências cruzadas | Estudar runtime e estratégia de integração antes de escolher GC final | Testes de retenção, referências e recuperação |
| APIs da Web | Fetch, storage, workers, mídia, canvas, etc. | Módulos conforme padrões; permissões por contexto | WPT por API e testes de integração |

```mermaid
flowchart LR
  DOC[Contexto do documento] --> EVT[Event loop]
  EVT --> JS[Motor JS candidato]
  JS <--> B[Bindings Web IDL]
  B <--> DOM[DOM]
  B --> API[APIs web autorizadas]
  API --> EVT
  DOM --> INV[Invalidação de estilo e layout]
  INV --> FRAME[Quadro]
```

Bloqueadores do motor Rust: interoperabilidade DOM/GC; desempenho de JavaScript real; workers; módulos; Intl; WebAssembly e seus objetos; bibliotecas nativas transitivas. Aprovar Boa exige comparar esses critérios com outros motores disponíveis, e não apenas a porcentagem Test262. Servo não é automaticamente compatível com Boa: a troca de motor requer adaptação substancial dos bindings e do ciclo de vida. Não usar V8 ocultamente para declarar o navegador final Rust puro.

Plano de provas locais (sem páginas externas): P-JS01 expressão e exceção; P-JS02 ordem de Promise/microtarefas; P-JS03 manipulação DOM e eventos; P-JS04 módulos com fixtures locais; P-JS05 descarte de documento e recuperação de memória. Cada prova deve registrar versão do runtime, resultados e lacunas.

### 10.3. Nimbo Adaptive: gerenciamento de recursos orientado ao computador inteiro

Fontes lidas:
- [components/performance_manager/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/performance_manager/README.md): registro de entidades, grafo, atributos, agregação, políticas e mecanismos de gerenciamento.
- [components/performance_manager/public/graph/page_node.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/performance_manager/public/graph/page_node.h): IsVisible, IsAudible, GetLifecycleState, GetMainFrameNodes e contexto de recursos.
- [components/performance_manager/public/graph/process_node.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/performance_manager/public/graph/process_node.h): GetProcessId, GetProcessType, GetFrameNodes, GetPrivateFootprint, GetResidentSet.
- Diretórios confirmados: public/graph (16 entradas) e freezing (15 entradas; freezing_policy.h). O código da política de congelamento ainda não foi lido.

O grafo local proposto contém entidades janela, aba, página, frame, processo e atividade protegida. A relação página-processo pode ser muitos-para-muitos: não somar a memória de um processo compartilhado uma vez para cada aba. Dados de consumo não devem identificar pessoas nem sair do computador.

| Estado proposto | Ação permitida | Condições de proteção |
|---|---|---|
| Foreground | Prioridade de interação e renderização | Nunca suspender automaticamente |
| Background | Limitar tarefas não essenciais conforme padrões | Áudio, chamadas, formulários e downloads preservados |
| Eligible | Candidato a economia | Verificar atividade, dependências e preferências |
| Frozen | Suspender tarefas elegíveis | Reativar rapidamente ao selecionar |
| Discarded | Descartar documento elegível e manter metadados recuperáveis | Não descartar estado não recuperável detectado; permitir exclusões por site |
| Restoring | Restaurar navegação e estado compatível | Indicar carregamento e não prometer recuperar toda a memória JS |

```mermaid
flowchart TD
  A[Medir pressão local de recursos] --> B{Pressão persistente}
  B -->|Não| N[Manter ou recuperar orçamento]
  B -->|Sim| C[Selecionar páginas elegíveis]
  C --> D{Atividade protegida ou estado não recuperável}
  D -->|Sim| P[Preservar]
  D -->|Não| F[Reduzir trabalho em segundo plano]
  F --> G{Pressão persiste}
  G -->|Não| N
  G -->|Sim| H[Congelar elegíveis]
  H --> I{Pressão persiste}
  I -->|Não| N
  I -->|Sim| J[Descartar elegíveis com estado recuperável]
  J --> K[Restaurar sob demanda]
```

Requisitos de controle: amostragem de baixo custo, janelas de observação, histerese, orçamento por contexto, prevenção de alternância excessiva e registro local de decisões. Nenhum limiar numérico será fixado como definitivo sem testes. Um modo estação de trabalho poderá reagir à pressão do sistema sem precisar coletar lista de aplicativos ou enviar informações sobre eles.

#### Protocolo de medição comparável

- Hardware inicial: i3-2120, Intel HD 2000, 8 GB RAM e SSD; registrar SO, drivers, energia, versão do navegador e configuração.
- Medir árvore inteira de processos por identidade/caminho, não apenas nome do executável. Distinguir memória privada comprometida, conjunto de trabalho e memória compartilhada; declarar a métrica.
- Ensaios: repouso, abertura a frio, abertura a quente, 5/10/20 abas com fixture definida, vídeo/áudio, troca de abas, restauração de sessão e trabalho concorrente com CAD.
- Repetir no mínimo cinco vezes por cenário quando houver implementação, informar mediana e dispersão; medir latência de interação, tempo de navegação, CPU e memória total. Controlar cache, extensões, filtros, sites e processos externos.
- Separar comparação com anúncios bloqueados em ambos os navegadores de comparação com configurações padrão. Não usar diferença causada apenas por publicidade como prova de superioridade do motor.
- As metas do README são objetivos, não medições. Menos RAM com recarregamentos frequentes ou perda de estado não configura sucesso.

### 10.4. Interface nativa: fidelidade funcional sem dependência do motor

Fontes lidas: [chrome/browser/ui/views/frame/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/views/frame/README.md) (hierarquia da janela) e [chrome/browser/ui/views/omnibox/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/views/omnibox/README.md) (campo e popup de sugestões). As listagens frame (231 entradas), tabs (80 entradas) e omnibox (122 entradas) confirmaram browser_view.h, tab_strip.h, tab.h e omnibox_view_views.h. A UI real do Chrome ainda não foi capturada nem medida.

| Superfície | Estado e comportamento a reproduzir | Casos de teste propostos |
|---|---|---|
| Janela | Maximizar/restaurar, mover, redimensionar, DPI e monitores | DPI 100/125/150%, teclado e mouse, restauração de geometria |
| Abas | Abrir, fechar, duplicar, fixar, mover, agrupar e selecionar | Ordem, overflow, estado ativo, atalhos e menus |
| Omnibox | URL/pesquisa, edição, sugestões locais, foco e seleção | Ctrl+L, Enter, Esc, colar, IME; distinguir URL digitada e confirmada |
| Navegação | Voltar, avançar, atualizar, cancelar | Estado correto dos botões e histórico |
| Favoritos | Barra, pastas, organização e menu | Ctrl+D, mover item, persistir sem perda |
| Downloads | Progresso, pausa/cancelamento quando suportados e histórico | Estado acessível, persistência e feedback |
| Menus | Três pontos, contexto, teclado e submenus | Ordem de foco, Escape, abertura e fechamento previsíveis |
| Configurações | Pesquisa, categorias, preferências e permissões | Alteração persistente, feedback, restauração |
| Perfis | Separação local, troca e janela privada | Dados sintéticos isolados; sem conta obrigatória |
| Temas | Claro, escuro e sistema | Contraste, cores consistentes e foco visível |
| Acessibilidade | Semântica dos controles, navegação por teclado e escala | Leitor de tela no Windows, UI Automation e foco |
| Segurança | Indicadores de origem e avisos inteligíveis | Sem conteúdo web imitar controles privilegiados |

```mermaid
flowchart TD
  W[Janela nativa do SO] --> H[Frame Nimbo e controles]
  H --> T[Faixa de abas]
  H --> O[Omnibox e comandos]
  H --> B[Barra de favoritos]
  H --> P[Superfície de página isolada]
  O --> S[Popup de sugestões]
  T --> M[Modelo de abas]
  O --> C[Controlador de comandos]
  C --> M
  M --> P
  H --> AX[Árvore de acessibilidade nativa]
```

Proposta de organização: nimbo-ui possui modelo de comandos, estado de janela e widgets nativos; nimbo-core possui navegação, sessão e políticas; nimbo-platform encapsula APIs Windows; conteúdo web não ganha privilégio de UI. Não usar HTML em WebView/Electron para ocultar uma dependência Chromium na distribuição final. O kit gráfico será selecionado por comparação reproduzível de Iced, outras opções nativas em Rust e fallback de software; nenhuma escolha definitiva nesta rodada.

Inventário visual futuro: registrar edição/versão do Chrome, idioma, DPI, estados de janela e capturas de referência com dados sintéticos; definir tokens de geometria, tipografia, cor, espaçamento, transições e estados; validar por comparação visual e testes de interação. Usar marca, ícones e ativos próprios. Não chamar esta matriz de design final ou clone pixel-perfect.

### 10.5. Ordem de investigação e portões técnicos

| Pacote | Dependência | Entrega verificável |
|---|---|---|
| P1 | Nenhuma | Matriz de candidatos e licenças, incluindo componentes C/C++ transitivos |
| P2 | P1 | Prova de UI nativa, teclado/IME e software no hardware alvo |
| P3 | P1 | Prova de DOM/estilo/layout/pintura com fixtures locais |
| P4 | P1 e P3 | Prova de integração JS, DOM e event loop |
| P5 | P2 a P4 | Prova de composição integrada, métricas e gerenciamento de abas |
| P6 | Modelo de segurança revisado e controles verificados | Integração de rede e navegação externa controlada |
| P7 | Evidências anteriores | Decisões arquiteturais e revisão das metas de paridade |

Não iniciar distribuição pública antes dos requisitos de isolamento, atualização, integridade e revisão de segurança. Não criar branches adicionais para essas investigações: AGENTS.md continua vigente.

### 10.6. Registro desta rodada

- 12 listagens de diretórios adicionais; 12 arquivos upstream lidos.
- 4 diagramas novos (renderização, bindings JS, política de recursos e UI).
- 9 entradas de rastreabilidade do caminho de renderização.
- 5 camadas de JavaScript e 5 provas de conceito propostas.
- 6 estados de gerenciamento de recursos e protocolo comparável.
- 12 superfícies de interface com casos de teste.
- 7 pacotes de investigação com dependências.
- Sem implementação, execução de testes, aprovação final de dependências ou binário.
- Permanecem pendentes: grafo GN resolvido, auditoria de licenças, análise de demais subsistemas, captura visual, benchmarks físicos e integração do motor.

A próxima rodada deve inventariar rede/armazenamento, extensão e serviços de privacidade/filtragem, distinguindo capacidades padronizadas de integrações proprietárias. A investigação continua no mesmo arquivo.

## 11. Quarta rodada — rede, armazenamento, extensões e privacidade

**Estado:** inventário técnico parcial, na revisão upstream fixada na seção 9. Foram verificadas 14 listagens de diretórios e consultados 13 arquivos (8 READMEs, 4 manifestos GN e 1 header). Uma tentativa de localizar content/browser/storage_partition como diretório retornou 404; o arquivo content/browser/storage_partition_impl.h foi encontrado e lido. A listagem net já havia sido consultada anteriormente. Nenhuma dependência foi aprovada, nenhum código de navegador foi implementado nesta rodada.

### 11.1. Rede: separação entre transporte e política de navegação

Fontes verificadas:
- [net/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/net/README.md): implementação da pilha de rede.
- [services/network/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/services/network/README.md): serviço de rede de baixo nível, distinção entre interfaces confiáveis e renderizador, custo de saltos entre tarefas, threads e processos.
- [net/cookies/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/net/cookies/README.md): ciclo de cookies, armazenamento e diferentes superfícies de acesso.
- [net/disk_cache/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/net/disk_cache/README.md): armazenamento de fluxos regulares e esparsos associados a chaves.
- Diretórios net/{http,dns,ssl,cert,quic,spdy,websockets,proxy_resolution,cookies,disk_cache,filter,url_request,traffic_annotation} confirmados na revisão fixada.

A arquitetura proposta não replica a árvore C++ literalmente. O serviço de rede deve executar transporte e gerenciamento de conexões, enquanto o controlador do navegador aplica as políticas de contexto, consentimento, permissões e filtragem necessárias. Limites de privilégio devem prevalecer sobre micro-otimizações.

| ID | Subsistema / referência | Responsabilidade Nimbo | Candidato ou abordagem | Aceite preliminar |
|---|---|---|---|---|
| NET01 | url, net/url_request | URL canônica e navegação | url + controlador próprio | Casos WHATWG URL; distinção entre URL digitada e efetiva |
| NET02 | net/dns | Resolução de nomes | SO / resolvedor Rust auditado | Cancelamento, cache, falhas previsíveis; DNS seguro opcional |
| NET03 | net/http, net/spdy | HTTP/1.1 e HTTP/2 | hyper + Tokio | Semântica HTTP, streaming, redirecionamentos e concorrência |
| NET04 | net/quic | HTTP/3 e QUIC | quinn/h3 como candidatos | Interoperabilidade, fallback seguro e consumo |
| NET05 | net/ssl, net/cert | TLS e verificação de certificados | rustls + provedor auditado | Rejeição de certificados inválidos e avisos claros |
| NET06 | net/proxy_resolution | Proxy e configurações de rede | APIs suportadas do sistema | Respeito a configurações, sem ignorar políticas locais |
| NET07 | net/websockets | WebSocket | biblioteca Rust candidata | Handshake, mensagens, encerramento e limites |
| NET08 | net/cookies | Cookies | implementação conforme padrões | Secure, HttpOnly, SameSite, domínio, caminho, expiração |
| NET09 | net/disk_cache | Cache de recursos | armazenamento Rust a selecionar | Validação, expiração, capacidade, limpeza e recuperação |
| NET10 | services/network | Contextos de rede | serviço intermediado com IPC definido | Isolamento entre contextos e cancelamento confiável |
| NET11 | net/filter | Decodificação de conteúdo | codecs Rust auditados | Limites de tamanho, memória e erro |
| NET12 | net/traffic_annotation | Inventário de comunicações | registro de egressos do próprio Nimbo | Finalidade, destinatário e controle explícitos |

As bibliotecas são hipóteses; verificar releases, licenças, suporte ao Windows e dependências nativas antes de adotá-las. Conformidade não decorre automaticamente de escolher uma biblioteca HTTP/TLS: Fetch, CORS, CSP, origem, políticas de cookies e cache exigem integração própria.

```mermaid
flowchart TD
    UI[Ação do usuário ou documento] --> CTRL[Controlador e contexto]
    CTRL --> POL[Políticas de origem e conteúdo]
    POL --> AD[Filtragem nativa]
    AD -->|Bloqueado| ERR[Resultado local]
    AD -->|Permitido| CACHE[Cache particionado]
    CACHE -->|Válido| RES[Resposta ao contexto autorizado]
    CACHE -->|Ausente ou vencido| NET[Serviço de rede]
    NET --> TLS[DNS transporte e TLS]
    TLS --> SITE[Servidor solicitado]
    SITE --> NET
    NET --> CHECK[Validar resposta e política]
    CHECK --> RES
```

Este é um diagrama funcional proposto, não o protocolo IPC definitivo. Redirecionamentos, subrecursos, workers e revalidação devem respeitar as políticas correspondentes. Conexões e buffers devem ter orçamentos e cancelamento; evitar novas threads por requisição, filas ilimitadas e retenção indiscriminada de respostas.

### 11.2. Armazenamento: contextos locais, integridade e recuperação

Fontes: [content/browser/storage_partition_impl.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/storage_partition_impl.h) expõe métodos para contexto de rede, gerenciador de cookies, quotas, sistema de arquivos, armazenamento DOM, IndexedDB e service workers. [storage/browser/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/storage/browser/BUILD.gn) referencia storage/common, Mojo, net e Blink public/common. A listagem storage/browser confirma blob, file_system e quota. Essas referências não provam que a mesma divisão seja necessária no Nimbo.

O projeto separará dados do navegador, dados de sites, cache descartável e segredos. Perfis locais são conjuntos de dados controlados pelo usuário, não perfis comerciais. A identidade de armazenamento deve contemplar perfil, contexto privado ou normal, origem e particionamento aplicável à API web. Não compartilhar chaves ou estado entre perfis.

| ID | Categoria | Persistência pretendida | Requisito de integridade |
|---|---|---|---|
| STO01 | Preferências e temas | Local por perfil | Atualização atômica e migração de esquema |
| STO02 | Favoritos | Local por perfil | Importação/exportação e recuperação |
| STO03 | Histórico | Local, configurável | Exclusão por intervalo ou item |
| STO04 | Abas, grupos e sessões | Metadados locais recuperáveis | Restaurar somente estados suportados |
| STO05 | Cookies | Conforme escopo e política | Isolamento, expiração e limpeza |
| STO06 | Web Storage | Conforme origem e contexto | Semântica de localStorage/sessionStorage |
| STO07 | IndexedDB | Local, particionado | Transações e recuperação de interrupções |
| STO08 | Cache Storage e service workers | Conforme regras da plataforma web | Quota, ciclo de vida e limpeza |
| STO09 | Cache HTTP | Descartável, com limites | Validação HTTP e isolamento |
| STO10 | Senhas e preenchimento | Cofre protegido e consentido | Autenticação quando aplicável; nunca em logs |
| STO11 | Downloads | Destino autorizado pelo usuário | Estado de transferência e nomes seguros |
| STO12 | Navegação privada | Contexto separado, sem histórico persistente por padrão | Limpeza ao encerrar; informar exceções como downloads e favoritos explícitos |

A escolha entre bancos embarcados em Rust e outros mecanismos de persistência exige prova de atomicidade, recuperação, concorrência, criptografia e dependências. Não selecionar um banco apenas pela linguagem. Caches não devem conter segredos desnecessários, e a exclusão deve abranger índices e metadados correspondentes. Documentar limites de eliminação física em SSDs e backups sem prometer apagamento irrecuperável.

```mermaid
flowchart LR
    P[Perfil local] --> N[Contexto normal]
    P --> I[Contexto privado separado]
    N --> A[Armazenamento por origem e partição]
    N --> H[Histórico favoritos e sessão]
    N --> V[Cofre protegido]
    I --> T[Estado temporário isolado]
    A --> Q[Gestor de quotas]
    T --> Q
    Q --> E[Limpeza conforme política]
    H --> M[Importação e exportação autorizadas]
    V --> M
```

Casos de aceite: dois perfis sintéticos não compartilham cookies; uma origem não lê dados de outra sem autorização prevista nos padrões; limpeza seletiva preserva os demais dados; interrupção de escrita não corrompe favoritos; quota não provoca crescimento ilimitado; encerramento de janela privada não deixa histórico de navegação normal; nenhuma credencial é registrada em diagnósticos.

### 11.3. Extensões: compatibilidade funcional, não mera instalação

Fontes consultadas: [extensions/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/extensions/README.md), [extensions/common/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/extensions/common/BUILD.gn), [extensions/browser/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/extensions/browser/BUILD.gn), [extensions/renderer/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/extensions/renderer/BUILD.gn). Os manifestos confirmam referências a módulos common, browser, renderer, API, permissões, recursos, Mojo e Content. As listagens também identificam diretórios de instalação, atualização, verificação de conteúdo, service workers e bindings. Não foram examinadas as implementações individuais dessas APIs.

| ID | Capacidade | Escopo pretendido | Dependência de entrega |
|---|---|---|---|
| EXT01 | Leitura de manifesto e identificação | Manifest V3; validar estrutura, versão e requisitos | Parser e registro |
| EXT02 | Instalação e remoção | Pacotes autorizados e procedência verificável | Integridade e UI |
| EXT03 | Permissões | APIs e hosts com consentimento explícito | Controlador de permissões |
| EXT04 | Ciclo de vida | Ativar, desativar, atualizar e remover | Registro e isolamento |
| EXT05 | Runtime e mensagens | Contextos próprios e APIs documentadas | JS, IPC e event loop |
| EXT06 | Storage | Dados separados por extensão e perfil | Armazenamento |
| EXT07 | Tabs e janelas | Operações permitidas sobre abas | Core e permissões |
| EXT08 | Action e popup | Ícone, popup legítimo e menu de extensão | UI |
| EXT09 | Content scripts | Execução apenas em contextos permitidos | Bindings e isolamento |
| EXT10 | Declarative Net Request | Regras declarativas compatíveis, sujeitas à política nativa | Rede e filtragem |
| EXT11 | Service workers | Eventos e ciclo de vida | Runtime e armazenamento |
| EXT12 | Opções e configurações | Páginas acessíveis e gerenciamento | UI e runtime |
| EXT13 | Atualizações | Verificação de integridade e permissões alteradas | Atualizador |
| EXT14 | Importação | Reinstalar extensões compatíveis de fontes autorizadas | Migração |

```mermaid
flowchart TD
    PK[Pacote de extensão autorizado] --> VAL[Validar formato e integridade]
    VAL --> MAN[Interpretar manifesto]
    MAN --> PER[Apresentar permissões]
    PER -->|Consentimento| REG[Registro de extensões]
    PER -->|Recusa| STOP[Não ativar]
    REG --> EX[Contexto de execução isolado]
    EX --> API[APIs mediadas]
    API --> CORE[Controlador do navegador]
    API --> ST[Armazenamento da extensão]
    REG --> UI[Painel de gerenciamento]
```

Extensões não devem receber acesso irrestrito a arquivos, ao cofre ou a contextos de outras extensões. Permissões adicionais exigem tratamento explícito. O objetivo é compatibilidade ampla com Manifest V3; distribuição via Chrome Web Store, instalação de CRX, assinaturas e APIs proprietárias dependem de regras e suporte verificáveis. Não prometer que todas as extensões do Chrome funcionarão. O Nimbo não deverá depender de uma extensão para sua política nativa de anúncios.

### 11.4. Publicidade, rastreamento e permissões

Fontes: [components/subresource_filter/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/subresource_filter/README.md) descreve o uso de regras e sinais de ativação para filtragem de subrecursos; o filtro de anúncios descrito no Chromium tem escopo de páginas que violam determinados padrões de publicidade. [components/privacy_sandbox/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/privacy_sandbox/README.md) registra controles de cookies de terceiros e publicidade. [components/permissions/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/permissions/README.md) distingue verificação de permissões, solicitações de documento, worker, origem e alterações de estado.

A política do Nimbo é diferente: bloqueio geral de publicidade identificável e rastreadores por padrão, ausência de publicidade própria e ausência de perfil publicitário. Separar segurança de navegação, preferências de privacidade e decisão de filtragem para que não haja confusão entre conteúdo bloqueado, permissão negada e site perigoso.

| ID | Área | Política proposta | Critério de teste |
|---|---|---|---|
| PRIV01 | Publicidade própria | Proibida, incluindo página inicial patrocinada | Auditoria de recursos e conexões |
| PRIV02 | Anúncios de terceiros | Filtrar solicitações e elementos identificáveis | Fixtures positivas e negativas |
| PRIV03 | Rastreadores | Filtrar quando identificados | Ausência de requisição no cenário controlado |
| PRIV04 | Pop-ups | Bloquear os abusivos e preservar ações legítimas | Abrir formulário solicitado e negar abertura não solicitada |
| PRIV05 | Cookies terceiros | Proteção por padrão com exceções sob controle do usuário | Login e isolamento em cenários sintéticos |
| PRIV06 | Permissões de câmera, microfone, localização e notificações | Solicitar conforme contexto e intenção; revogar no painel | Negar, conceder, expirar e revogar |
| PRIV07 | Telemetria comportamental | Não enviar ao mantenedor | Inspeção das conexões originadas pelo navegador |
| PRIV08 | Perfil comercial | Não construir nem persistir identificadores de publicidade | Revisão de esquemas e módulos |
| PRIV09 | Atualizações de filtros | Baixar listas versionadas de origem autorizada, sem histórico de navegação | Integridade, rollback e falhas de atualização |
| PRIV10 | Diagnósticos | Locais por padrão, sem segredos | Revisão de logs sintéticos |
| PRIV11 | Segurança de sites | Preservar avisos de certificado e proteção contra conteúdo perigoso | Testes locais de avisos e decisão de navegação |
| PRIV12 | Transparência | Painel com contadores locais e motivo geral de bloqueio | Informações úteis sem formar histórico comercial |

```mermaid
flowchart TD
    R[Recurso ou abertura de janela] --> CT[Contexto e intenção do usuário]
    CT --> SAFE[Política de segurança e permissões]
    SAFE -->|Negado| DENY[Negar com feedback adequado]
    SAFE -->|Permitido| RULE[Motor nativo de filtragem]
    RULE -->|Identificado como anúncio ou rastreador| BLOCK[Bloquear e atualizar contador local]
    RULE -->|Não identificado| LOAD[Carregar]
    LOAD --> COS[Filtragem cosmética compatível]
    COS --> VIEW[Conteúdo exibido]
```

Candidato inicial: adblock-rust, já listado no inventário. Avaliar formatos de regras, cobertura de filtros cosméticos, desempenho, falsos positivos, licenças das listas, atualização e uso de memória. Nenhuma lista é aprovada nesta rodada. A política não garante detecção de 100% dos anúncios, especialmente publicidade integrada ao conteúdo. Exceções explícitas e locais para corrigir incompatibilidades não significam introdução de publicidade própria ou monetização. Não criar proteção enganosa nem contornar autenticação, DRM ou paywalls.

### 11.5. Inventário de conexões externas do próprio navegador

Distinguir tráfego solicitado pelo usuário/site de tráfego originado por serviços do Nimbo. Esta é a política proposta; não existe implementação para medir ainda.

| Serviço | Quando comunicar | Dados mínimos | Política |
|---|---|---|---|
| Navegação | Ação do usuário ou API web permitida | Dados necessários ao protocolo | Conforme contexto e política |
| Pesquisa | Solicitação explícita | Termo pesquisado | Motor escolhido; sugestões remotas opcionais |
| Atualização do Nimbo | Verificação de versão | Plataforma e versão, sem identificador comportamental | Integridade e distribuição assinada |
| Atualização de filtros | Verificação periódica configurada | Identificador da lista e versão | Sem URL visitada |
| Sincronização | Adesão voluntária | Conteúdo cifrado e metadados mínimos necessários | Criptografia de ponta a ponta e revogação |
| Extensões | Instalação/atualização autorizada | Identificador e versão necessários | Fonte e permissões verificáveis |
| Relatório de falha | Somente envio explicitamente autorizado, se implementado | Diagnóstico revisado pelo usuário | Local por padrão |
| Publicidade e mensuração comercial | Nunca | Nenhum | Proibido |

Protocolo de validação futuro: ambiente de teste controlado com dados sintéticos; registrar conexões de inicialização, repouso, navegação local, atualização, sincronização opcional e encerramento; classificar destino e finalidade; confrontar com inventário; bloquear a promoção de versões com tráfego não explicado. Conexões de extensões e páginas devem ser atribuídas separadamente ao respectivo contexto.

### 11.6. Casos de aceitação integrados e ordem de execução

| Caso | Cenário local de teste | Resultado exigido |
|---|---|---|
| I01 | Página com imagem, estilo e script de origem autorizada | Carrega e renderiza sem tráfego do mantenedor |
| I02 | Recurso identificado em lista de teste | Bloqueio registrado localmente |
| I03 | Popup de formulário aberto por ação explícita | Preservar interação legítima |
| I04 | Popup não solicitado | Bloquear conforme política |
| I05 | Cookies de login de teste e troca de perfil | Sessões isoladas |
| I06 | Dados de site e limpeza seletiva | Remover dados escolhidos, preservar demais |
| I07 | Interrupção de cache/armazenamento | Recuperar sem perda de dados essenciais |
| I08 | Extensão de teste pede nova permissão | Não conceder silenciosamente |
| I09 | Atualização de filtro inválida | Preservar última versão válida |
| I10 | Abas de trabalho, áudio e pressão de memória | Adaptive preserva atividades protegidas |
| I11 | Inicialização e repouso com rede monitorada | Nenhuma transmissão comportamental |
| I12 | Configuração de proxy e falha TLS de teste | Respeitar política e mostrar erro inteligível |

Dependências para implementação: (1) contratos de contexto/IPC e modelo de ameaças; (2) rede e armazenamento com fixtures locais; (3) filtragem e permissões; (4) APIs web integradas; (5) runtime de extensões em contextos separados; (6) atualização, revisão de segurança e conformidade. Executar provas locais antes de liberar navegação externa. Os casos acima são critérios propostos, não testes executados.

### 11.7. Registro desta rodada

- 14 listagens bem-sucedidas, das quais 13 não haviam sido registradas nesta sequência; 1 caminho de diretório inexistente corrigido.
- 13 arquivos upstream consultados, incluindo documentação e manifestos já conhecidos; 4 novos manifestos GN.
- 12 capacidades de rede, 12 categorias de dados, 14 capacidades de extensões, 12 políticas de privacidade.
- 4 novos fluxogramas, 8 categorias de comunicação externa e 12 cenários de aceitação integrada.
- Nenhuma biblioteca, licença ou API proprietária declarada definitivamente aprovada.
- Pendente: grafo GN resolvido, aprofundamento dos demais subsistemas, migração/sincronização e multimídia, auditoria de dependências e licenças, captura visual e provas executáveis.
- Próxima rodada: migração consentida, cofre de senhas, sincronização, mídia/PDF/impressão e acessibilidade; consolidar lacunas de paridade com Chrome.

A investigação permanece no mesmo arquivo e respeita AGENTS.md. Nenhuma branch nova é necessária.

## 12. Quinta rodada — migração, cofre, sincronização, mídia, PDF, impressão e acessibilidade

**Estado:** inventário técnico parcial, na revisão upstream fixada na seção 9. Consultadas 14 listagens de diretórios e 14 arquivos upstream (8 READMEs, 2 headers e 4 manifestos GN), incluindo referências previamente conhecidas. Os caminhos e responsabilidades abaixo não representam implementações concluídas. O objetivo é oferecer a experiência cotidiana do Chrome sem serviços comerciais obrigatórios, mantendo o projeto independente.

### 12.1. Nimbo Migration — mudar de navegador em uma operação

Fontes verificadas: [components/user_data_importer/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/user_data_importer/README.md), [components/password_manager/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/password_manager/README.md), [components/autofill/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/autofill/README.md). Listagens confirmam components/user_data_importer/common, chrome/browser/ui/views/importer, components/password_manager/{core,content,services,ios} e components/autofill/{core,content,android,ios}. O Chromium separa componentes centrais de integração com o motor e a interface; o importador recebe dados de fontes externas. Isso não significa que suas APIs privadas ou dados protegidos estejam disponíveis a outros navegadores.

Requisito de produto: um assistente de migração, uma seleção das categorias disponíveis, um consentimento explícito e um relatório final. Evitar pedir exportações individuais quando existir um mecanismo oficial integrado. A experiência deve apresentar antecipadamente o que não pode ser importado.

| ID | Categoria | Destino | Limite ou condição |
|---|---|---|---|
| MIG01 | Favoritos e pastas | nimbo-storage | Formato documentado e hierarquia preservada |
| MIG02 | Histórico | nimbo-storage | Fonte autorizada e formato suportado |
| MIG03 | Abas e janelas | nimbo-tabs | URLs e metadados recuperáveis; não prometer estado JS |
| MIG04 | Grupos e abas fixadas | nimbo-tabs | Importar quando houver formato suportado |
| MIG05 | Preferências de aparência | nimbo-ui | Mapear equivalências; informar incompatibilidades |
| MIG06 | Preferências de navegação | nimbo-core | Aplicar apenas campos conhecidos; segurança não pode ser reduzida silenciosamente |
| MIG07 | Senhas | nimbo-vault | Importação por fluxo oficialmente suportado, autorizado e autenticado |
| MIG08 | Preenchimento de formulários | nimbo-vault | Consentimento específico; minimizar dados sensíveis |
| MIG09 | Extensões | nimbo-extensions | Reinstalar de fonte autorizada; revisar permissões |
| MIG10 | Perfis locais | nimbo-storage | Identidade separada e destino explícito para cada perfil |
| MIG11 | Contas de e-mail e serviços | fluxo assistido | Login normal e oficial; não copiar tokens nem prometer sessão persistente |
| MIG12 | Sessões autenticadas | somente mecanismo oficial quando existir | Não acessar, extrair, decifrar ou transplantar cookies/tokens de outros navegadores |
| MIG13 | Temas e preferências por site | nimbo-ui / privacy | Compatibilidade e consentimento; nenhuma permissão sensível herdada silenciosamente |
| MIG14 | Reimportação e desfazer | nimbo-migration | Operação idempotente quando possível, relatório e reversão sem apagar dados anteriores |

```mermaid
flowchart TD
  A[Assistente de primeira abertura] --> B[Escolher fonte e perfil]
  B --> C[Apresentar categorias suportadas e limitações]
  C --> D[Consentimento e autenticação quando exigida]
  D --> E[Validar dados autorizados]
  E --> F[Importar para destino selecionado]
  F --> G[Verificar integridade e registrar resumo]
  G --> H{Serviços exigem login?}
  H -->|Sim| I[Abrir autenticação oficial solicitada]
  H -->|Não| J[Concluir migração]
  I --> J
```

Contrato proposto: prévia sem exibir segredos; progresso por categoria; cancelamento sem corromper destino; importação não destrutiva; deduplicação com regra documentada; relatório de itens importados, ignorados e incompatíveis; origem preservada; nenhum conteúdo sensível no relatório. Operações com dados pessoais exigem autorização do titular. Não contornar proteções do navegador de origem, do sistema operacional ou dos provedores de identidade. Arquivos de exportação sensíveis, quando indispensáveis e fornecidos pelo usuário, devem ser tratados com avisos e mínimo tempo de retenção.

Critério central de usabilidade: uma pessoa com diversos perfis e e-mails deve conseguir importar os dados suportados sem configurar manualmente cada categoria. Autenticar novamente contas que exigem login é uma limitação legítima, não uma falha a ser resolvida por cópia de credenciais. Google Sync não é um requisito de integração não autorizada.

### 12.2. Nimbo Vault — senhas e preenchimento sem coleta comercial

Fontes: [components/password_manager/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/password_manager/README.md) descreve separação em core, integração com Content e UI de navegador; [components/autofill/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/autofill/README.md) descreve camadas de browser, renderer e abstrações de preenchimento. A implementação Nimbo será independente, com dados protegidos e uso voluntário.

| ID | Funcionalidade proposta | Critério de aceite |
|---|---|---|
| VAU01 | Cofre por perfil | Segredos protegidos em repouso, acesso mediado pelo controlador |
| VAU02 | Salvar credencial | Consentimento explícito, confirmação de origem |
| VAU03 | Preencher credencial | Somente contexto autorizado; opção de não preencher |
| VAU04 | Editar e remover | Alterações consistentes e reversão quando aplicável |
| VAU05 | Gerar senha | Aleatoriedade criptográfica de biblioteca auditada |
| VAU06 | Mostrar ou exportar | Ação explícita, reautenticação apropriada e aviso de risco |
| VAU07 | Preenchimento de endereços e formulários | Seleção voluntária de campos; separação de credenciais |
| VAU08 | Passkeys / WebAuthn | APIs oficiais do SO e padrões; sem exportar chaves privadas indiscriminadamente |
| VAU09 | Sincronização opcional de segredos | Opt-in separado, criptografia ponta a ponta, recuperação revisada |
| VAU10 | Auditoria de privacidade | Nenhuma senha, token ou valor de formulário em logs, telemetria ou fixtures reais |

A interface não deve induzir preenchimento em páginas com origem incorreta. O motor de páginas não recebe acesso geral ao cofre. Não criar criptografia própria nem selecionar algoritmo apenas por desempenho; revisar bibliotecas, armazenamento de chaves e modelo de ameaças antes de implementar. Windows deverá utilizar mecanismos de proteção suportados pelo sistema quando necessários; isso é uma fronteira de plataforma, não uma dependência Chromium. Testes utilizarão apenas contas e credenciais sintéticas.

### 12.3. Nimbo Sync — sincronização voluntária e independente

Fonte: [components/sync/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/sync/README.md) descreve arquitetura em camadas, com serviço, configurações de tipos de dados, agendamento, engine, modelos e componentes criptográficos. A listagem confirma engine, model, service, protocol, nigori e invalidations. [components/sync_bookmarks/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/sync_bookmarks/README.md) remete à documentação geral. Não reutilizar identidades, tokens ou endpoints privados do Google.

Proposta: o navegador é plenamente funcional offline, sem conta Nimbo. A sincronização, se habilitada, permitirá selecionar categorias e dispositivos. O transporte remoto não deve ser capaz de ler o conteúdo protegido; metadados inevitáveis, como tamanho e horário de comunicação, devem ser minimizados e documentados. Nenhum servidor é escolhido nesta fase.

| ID | Capacidade | Requisito |
|---|---|---|
| SYNC01 | Configuração por categoria | Favoritos, preferências, abas, histórico e senhas optativos separadamente |
| SYNC02 | Dispositivos | Pareamento autorizado, lista local de dispositivos e revogação |
| SYNC03 | Confidencialidade | Criptografia ponta a ponta com bibliotecas revisadas |
| SYNC04 | Mudanças locais | Fila persistente, sincronização após reconexão |
| SYNC05 | Conflitos | Política determinística por tipo de dado; não sobrescrever silenciosamente segredos divergentes |
| SYNC06 | Exclusão | Propagar intenção de exclusão conforme política; evitar ressurgimento indevido |
| SYNC07 | Recuperação | Explicar consequências de perda de chaves; não prometer recuperação impossível |
| SYNC08 | Desativação | Interromper envio, permitir gestão e exclusão de dados remotos |
| SYNC09 | Orçamento | Backoff e limitação de tarefas, sem prejudicar CAD ou áudio |
| SYNC10 | Privacidade | Proibir uso de dados ou metadados para publicidade ou perfil comercial |

```mermaid
flowchart LR
  A[Dispositivo A autorizado] --> LA[Dados e fila locais]
  LA --> E[Proteção ponta a ponta]
  E --> T[Transporte opcional]
  T --> S[Armazenamento remoto cifrado]
  S --> T2[Transporte]
  T2 --> D[Validação e abertura no dispositivo B]
  D --> C[Resolução de conflitos]
  C --> LB[Dados locais do dispositivo B]
```

Portão de segurança: definir modelo de ameaças, recuperação e revogação; revisão independente antes de sincronizar senhas reais; validação de integridade, conflitos, migrações de esquema e indisponibilidade do servidor. O Google pode continuar sendo um serviço web acessado normalmente pelo usuário, sem que o Nimbo precise reproduzir Chrome Sync.

### 12.4. Nimbo Media — áudio e vídeo com orçamento de recursos

Fontes: [media/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/media/README.md) separa captura, saída de áudio, decodificação, demux, formatos, GPU, serviços e CDM; [media/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/media/BUILD.gn) confirma o alvo media e alvos de testes de diversos subsistemas. Listagens confirmam media/filters (193 entradas), media/formats (10 entradas, incluindo mp4, webm, hls e webcodecs), e diretórios de áudio, vídeo, captura, webrtc, gpu, parsers e cdm.

| ID | Capacidade | Destino proposto | Aceite |
|---|---|---|---|
| MED01 | Elementos HTML audio e video | nimbo-media / render | Play, pause, seek, volume, eventos e estados |
| MED02 | Demux e leitura de containers | nimbo-media | MP4, WebM e outros conforme seleção auditada |
| MED03 | Decodificação de áudio | nimbo-media | Matriz de codecs, qualidade e sincronismo |
| MED04 | Decodificação de vídeo | nimbo-media | Matriz de codecs e resoluções reais |
| MED05 | Saída de áudio | nimbo-platform | Dispositivo padrão, alteração de dispositivo e falhas |
| MED06 | Aceleração de vídeo | nimbo-platform / graphics | Detectar capacidade efetiva; fallback sem travamentos |
| MED07 | Legendas e trilhas | nimbo-media / accessibility | Seleção, exibição, sincronismo e contraste |
| MED08 | Fullscreen e controles | nimbo-ui | Teclado, foco, saída previsível |
| MED09 | Picture-in-picture | nimbo-ui | Janela separada, comportamento coerente |
| MED10 | MSE e Web Audio | nimbo-media / script | Conformidade e limites de recursos |
| MED11 | Captura de microfone e câmera | nimbo-platform / privacy | Permissões explícitas e indicadores |
| MED12 | WebRTC | nimbo-media | Chamadas e conectividade conforme padrões |
| MED13 | Media Session | nimbo-media / platform | Controles de mídia e estado de reprodução |
| MED14 | EME e DRM | capacidade condicionada | Licenças, certificação e suporte oficial; sem contorno |
| MED15 | Reprodução em segundo plano | nimbo-adaptive | Preservar música durante CAD; limitar apenas tarefas elegíveis |

Candidatos de investigação, não aprovados: Symphonia para partes da demux/decodificação de áudio; rubato para reamostragem; cpal para áudio de plataforma; implementações Rust de WebRTC a avaliar. Cada codec necessita verificação individual de conformidade, licença, patentes, dependências e desempenho. Não pressupor que um container suportado implique todos os codecs suportados. O suporte a Widevine/DRM e codecs sujeitos a licença pode ser uma lacuna permanente ou condicional; não anunciar compatibilidade antes de verificá-la.

```mermaid
flowchart TD
  S[Fonte de mídia autorizada] --> D[Demux e buffers limitados]
  D --> A[Decodificação de áudio]
  D --> V[Decodificação de vídeo]
  A --> CLK[Relógio de mídia]
  V --> CLK
  CLK --> O[Saída de áudio]
  CLK --> G[Superfície de vídeo]
  AD[Adaptive] --> D
  AD --> V
  UI[Controles e acessibilidade] --> CLK
```

Testes de hardware: áudio contínuo durante pressão de CPU e RAM, latência e frames perdidos, sincronismo A/V, consumo de todos os processos e estabilidade em software. Intel HD 2000 não deve ser tratada como capaz de acelerar todos os codecs modernos; medir resoluções e formatos realmente utilizáveis. O navegador não deve anunciar uma capacidade não suportada nem tentar mascarar falhas pela redução silenciosa de qualidade.

### 12.5. PDF, documentos e impressão

Fontes: [pdf/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/pdf/README.md) distingue componentes PDF de baixo nível e integração superior e indica execução em processos isolados; [pdf/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/pdf/BUILD.gn) referencia PDFium, Skia, printing e componentes de acessibilidade. [printing/README.md](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/printing/README.md) descreve fronteira de impressão de baixo nível; [printing/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/printing/BUILD.gn) confirma alvos printing_base, settings, metafile e printing. As listagens também confirmam pdf/loader, pdf/pdfium, printing/backend, printing/sandbox e a interface de pré-visualização em chrome/browser/ui/webui/print_preview.

| ID | Funcionalidade | Critério de aceitação |
|---|---|---|
| PDF01 | Abrir PDF local ou autorizado da web | Tratamento de erros, progressividade quando suportada |
| PDF02 | Navegação entre páginas | Número, miniaturas e rolagem |
| PDF03 | Zoom, ajuste e rotação | Geometria correta e legibilidade |
| PDF04 | Pesquisa e seleção de texto | Unicode e ordem de leitura conforme documento |
| PDF05 | Links e marcadores | Navegação explícita e validação |
| PDF06 | Baixar e salvar | Destino autorizado, nome seguro |
| PDF07 | Impressão | Escala, orientação, tamanho e visualização |
| PDF08 | Acessibilidade | Árvore semântica quando disponível; informar limitações de documentos não marcados |
| PDF09 | Formulários e anotações | Escopo futuro, salvar sem corromper original |
| PDF10 | Limites e isolamento | Documentos inválidos ou grandes não derrubam o navegador |
| PRINT01 | Pré-visualização de página web | Layout de impressão e quebras de página |
| PRINT02 | Configuração e impressão nativa | Impressoras do SO, margens e estado de tarefa |
| PRINT03 | Salvar em PDF | Saída válida, texto e geometria preservados |
| PRINT04 | Cancelamento e erro | Sem reenvios silenciosos nem vazamento de documentos |

Estratégia proposta: avaliar soluções Rust para interpretação, renderização e geração de PDF separadamente. Não presumir que uma biblioteca de geração de PDF também renderize documentos arbitrários. Manter conteúdo de PDF isolado e impor limites de memória e processamento. Para documentos de engenharia, testar escala, dimensão, fontes e impressão a partir de fixtures com medidas conhecidas; não declarar precisão técnica sem validação. Não copiar PDFium para uma distribuição que se anuncie independente de componentes C++.

### 12.6. Acessibilidade como requisito de fundação

Fontes: [ui/accessibility/ax_tree.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/ax_tree.h) contém declarações para observação e atualização de árvore e busca por identificador; [ui/accessibility/ax_node_data.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/ax_node_data.h) expõe atributos, estados e ações; [ui/accessibility/BUILD.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/BUILD.gn) registra módulos ax_base, accessibility_internal e integração de plataforma. Listagens confirmam ui/accessibility/platform e iaccessible2. Não houve teste com leitor de tela ou análise completa da integração Windows nesta rodada.

| ID | Superfície | Aceite preliminar |
|---|---|---|
| AX01 | Semântica de UI nativa | Nome, papel, valor, estado e ação dos controles |
| AX02 | Árvore de conteúdo web | Semântica DOM/ARIA e atualização incremental coerente |
| AX03 | Teclado | Acesso a controles e atalhos sem mouse |
| AX04 | Foco | Indicador visível, ordem lógica e retorno após menus/diálogos |
| AX05 | Leitores de tela | Teste Windows Narrador e NVDA em cenários definidos |
| AX06 | Escala e zoom | DPI, zoom de página e ampliação sem perda de controles |
| AX07 | Contraste e temas | Modo claro, escuro e contraste do sistema |
| AX08 | Movimento | Respeitar preferência de redução de animações |
| AX09 | Entrada de texto | IME, idiomas, composição, seleção e edição |
| AX10 | Mídia e PDF | Controles acessíveis, legendas e conteúdo semântico disponível |
| AX11 | Avisos de segurança | Mensagem clara, foco correto e ações acessíveis |
| AX12 | Atualizações de estado | Eventos de foco, progresso e alteração sem excesso de notificações |

```mermaid
flowchart LR
  UI[Controles nativos] --> AX[Modelo semântico]
  WEB[DOM e semântica web] --> AX
  PDF[Semântica de documento disponível] --> AX
  AX --> P[Adaptador de acessibilidade Windows]
  P --> AT[Leitor de tela e tecnologias assistivas]
  AT --> ACT[Ações mediadas]
  ACT --> UI
  ACT --> WEB
```

Avaliar APIs Windows suportadas e integração nativa desde o primeiro protótipo. A acessibilidade não poderá ser acrescentada apenas depois da otimização: os contratos de foco, teclado e semântica influenciam a arquitetura da UI. Os padrões WAI-ARIA e testes pertinentes de WPT serão referências para conteúdo web; testes manuais com tecnologias assistivas continuam indispensáveis.

### 12.7. Matriz inicial de lacunas de paridade e gates

| Área | Risco de paridade | Dependência para fechar a decisão |
|---|---|---|
| Migração | Dados protegidos e sessões incompatíveis | Formatos e interfaces oficiais por versão; prova autorizada com dados sintéticos |
| Sincronização | Serviços privados Google e recuperação de chaves | Protocolo próprio revisado e opt-in |
| Cofre | Fronteiras de origem e proteção de segredos | Modelo de ameaças e auditoria antes de dados reais |
| Extensões | APIs incompletas e loja proprietária | Matriz por API e distribuição autorizada |
| Mídia | Codecs, patentes, DRM e GPU antiga | Matriz de suporte, licença e testes físicos |
| PDF | Precisão visual, texto, documentos complexos | Avaliação de motor Rust e fixtures |
| Impressão | Integração SO e escalas | Provas nativas e documentos de referência |
| Acessibilidade | Integração com leitores de tela e conteúdo web | Testes manuais e automatizados desde o protótipo |
| Motor web | Compatibilidade JS/DOM e APIs | WPT, Test262 e testes de integração |
| Atualizações e segurança | Manutenção contínua e integridade | Modelo de distribuição, atualização assinada, auditoria |

Critérios de aceite integrados propostos: migrar dois perfis sintéticos sem misturar dados; reimportar favoritos sem duplicação não intencional; relatório de serviços que exigem login; salvar e preencher credencial fictícia somente por ação autorizada; conflito de favoritos entre dois dispositivos; revogação e operação offline; reproduzir áudio enquanto outra aplicação utiliza recursos; abrir documento PDF e imprimir escala conhecida; completar navegação e configurações só por teclado; ler avisos de segurança com leitor de tela. Nenhum desses testes foi executado.

### 12.8. Registro e próxima rodada

- 14 listagens bem-sucedidas (incluindo media, previamente consultada); 14 arquivos lidos (incluindo importer README, previamente lido).
- 4 novos fluxogramas: migração, sincronização, mídia e acessibilidade.
- 14 requisitos de migração; 10 de cofre; 10 de sincronização; 15 de mídia; 14 de PDF/impressão; 12 de acessibilidade.
- 10 áreas de lacuna de paridade registradas.
- Próximo pacote: auditoria de licenças e dependências candidatas em Rust, incluindo revisão/versionamento, dependências nativas, cobertura de recursos e compatibilidade legada; consolidar rastreabilidade e estabelecer critérios de fechamento da etapa 1.
- Pendentes estruturais: grafo GN efetivo, levantamento visual de referência, testes físicos, builds e auditoria de segurança. O inventário não equivale a implementação.

Nenhum novo arquivo ou branch é necessário. A política de AGENTS.md permanece vigente.

## 13. Sexta rodada — pré-auditoria de bibliotecas Rust e licenças

**Estado:** 15 repositórios candidatos investigados. Metadados GitHub, revisões de branches e 22 manifestos Cargo lidos (15 raízes e 7 manifestos de crates). A tabela fixa revisões exatas de pesquisa; versões encontradas em branches de desenvolvimento não são versões publicadas, estáveis ou aprovadas. Nenhuma biblioteca foi incorporada ao Nimbo nesta rodada. Não houve resolução Cargo, compilação, medição nem auditoria de segurança transitiva.

### 13.1. Matriz rastreável de candidatos

As licenças e versões abaixo vêm das declarações Cargo nos snapshots, com herança de workspace quando aplicável. Não substituir a verificação dos textos LICENSE, avisos, arquivos individuais e componentes vendorizados por metadados GitHub. MSRV é a versão mínima declarada da ferramenta Rust, não garantia de compatibilidade do executável com uma CPU, GPU ou edição do Windows.

| Candidato | Revisão e manifesto | Versão declarada | Licença declarada | Rust mínimo declarado | Triagem e lacunas |
|---|---|---|---|---|---|
| Servo | [cff4b61ccd](https://github.com/servo/servo/blob/cff4b61ccd9355e7eef3464f1f971601e519ab79/Cargo.toml) | 0.9.0 | MPL-2.0 | 1.89.0 | Referência de arquitetura; mozjs, aws-lc-sys e libz-sys declarados. Não atende ao requisito Rust puro como conjunto. |
| Boa | [a16783b107](https://github.com/boa-dev/boa/blob/a16783b107ffe5836a7900260995a01d53601271/core/engine/Cargo.toml) | 0.22.0 | Unlicense OR MIT | 1.100.0 | Priorizar prova JS/DOM. Intl opcional; validar toolchain, GC e dependências. |
| html5ever | [a9c73a6fbb](https://github.com/servo/html5ever/blob/a9c73a6fbb0769748a6b5782c024f13ff19018a0/Cargo.toml) | 0.40.1 | MIT OR Apache-2.0 | 1.85 | Priorizar parser HTML; não fornece DOM completo nem layout. |
| Stylo | [c8875e6aa6](https://github.com/servo/stylo/blob/c8875e6aa6cd8b83afc1677fa6834c932b96d886/style/Cargo.toml) | 0.26.0 | MPL-2.0 | Não confirmada | Prova CSS com configuração Servo; links declarado, bindgen opcional; investigar geração e dependências. |
| wgpu | [cf742e1dc3](https://github.com/gfx-rs/wgpu/blob/cf742e1dc3c66830644fee5e7ce2b97712ecc64a/wgpu/Cargo.toml) | 31.0.0 | MIT OR Apache-2.0 | 1.87.0 (crate); 1.95 (workspace) | Backend GPU opcional; DX12, Vulkan, GLES e Metal declarados. Não assumir suporte à HD 2000. |
| tiny-skia | [3f723f61b2](https://github.com/linebender/tiny-skia/blob/3f723f61b2553fef01a515086a013369c5e2661b/Cargo.toml) | 0.12.0 | BSD-3-Clause | Não confirmada | Priorizar rasterização CPU; SIMD/PNG configuráveis; não é substituto integral do Skia. |
| rustls | [8745f77247](https://github.com/rustls/rustls/blob/8745f772473f5959cb97b003a5150e799fc1ec71/rustls/Cargo.toml) | 0.24.0-dev.4 | Apache-2.0 OR ISC OR MIT | 1.85 | Provedor criptográfico precisa de decisão separada; workspace menciona aws-lc-rs, ring e OpenSSL, sem provar ativação no binário. |
| Tokio | [664b1d8667](https://github.com/tokio-rs/tokio/blob/664b1d866772c69aa8358a0fe9059919c70bbf22/tokio/Cargo.toml) | 1.54.2 | MIT | 1.85 | Priorizar prova de runtime; features mínimas, Windows APIs e libc condicionais. |
| hyper | [2a6eef70df](https://github.com/hyperium/hyper/blob/2a6eef70dfab92c47225e7ed66a22800de2b9ee0/Cargo.toml) | 1.13.1 | MIT | 1.63 | Priorizar HTTP; features selecionadas e integração Fetch/cache/cookies. |
| adblock-rust | [55cca426c9](https://github.com/brave/adblock-rust/blob/55cca426c9f4ae39a7122e089dc2d51a38ad2408/Cargo.toml) | 0.13.9 | MPL-2.0 | Não confirmada | Priorizar bloqueio; default single-thread e regex; medir listas, memória, licenças e falsos positivos. |
| Iced | [1778a675d3](https://github.com/iced-rs/iced/blob/1778a675d3183f40c2e7cc2ab3234fe03cdba734/Cargo.toml) | 0.15.0-dev | MIT | 1.93 | Prova comparativa de UI; defaults wgpu e vello-cpu; testar configuração CPU sem GPU moderna. |
| Wasmtime | [150776ea0b](https://github.com/bytecodealliance/wasmtime/blob/150776ea0b44aca413f97aa259968c9c7da83649/crates/wasmtime/Cargo.toml) | 53.0.0-dev | Apache-2.0 WITH LLVM-exception | 1.98.0 (workspace) | Prova Wasm posterior; Cranelift/Winch opcionais e cc opcional; não implementa WebAssembly JS API por si só. |
| ICU4X | [0b53a2a1cb](https://github.com/unicode-org/icu4x/blob/0b53a2a1cbe7214c9b170e24e5157e0966c67bb0/Cargo.toml) | 2.4.0 | Unicode-3.0 | 1.88 | Investigar Intl, Unicode, segmentação e dados; não presumir cobertura integral ICU. |
| Symphonia | [a0fded45fa](https://github.com/pdeljanov/Symphonia/blob/a0fded45fa47152393f544ce1a65fa56c9b3a46a/symphonia/Cargo.toml) | 0.6.1 | MPL-2.0 | 1.85 | Prova de áudio; AAC/MP3 opcionais, não confundir suporte de áudio com vídeo; revisar patentes. |
| cpal | [371bcadeaa](https://github.com/RustAudio/cpal/blob/371bcadeaae13d0f8f05a78da10f324c745fa83c/Cargo.toml) | 0.19.0 | Apache-2.0 | 1.85 | Prova de I/O de áudio Windows; dependências de SO por plataforma, medir estabilidade. |

### 13.2. Evidência adicional e divergências de licença

- Servo: [workspace fixado](https://github.com/servo/servo/blob/cff4b61ccd9355e7eef3464f1f971601e519ab79/Cargo.toml) declara mozjs = 0.28.0 com features intl e libz-sys, aws-lc-rs com aws-lc-sys e cc. São dependências declaradas; confirmar quais estão efetivamente ativas por alvo. Não aprovar o Servo completo como solução Rust puro.
- Boa: [workspace](https://github.com/boa-dev/boa/blob/a16783b107ffe5836a7900260995a01d53601271/Cargo.toml) declara Unlicense OR MIT, enquanto o GitHub classificava MIT. O manifesto engine herda licença e MSRV. Não interpretar a versão de desenvolvimento como compilável no ambiente local sem confirmar disponibilidade do compilador exigido.
- Stylo: manifesto da crate declara MPL-2.0, mas os metadados gerais do repositório não forneceram licença. A presença de bindgen opcional e links exige investigação da configuração escolhida.
- wgpu: [workspace](https://github.com/gfx-rs/wgpu/blob/cf742e1dc3c66830644fee5e7ce2b97712ecc64a/Cargo.toml) declara MIT OR Apache-2.0, enquanto o GitHub classificava Apache-2.0. O MSRV do workspace difere do manifesto individual.
- rustls: [workspace](https://github.com/rustls/rustls/blob/8745f772473f5959cb97b003a5150e799fc1ec71/Cargo.toml) menciona provedores nativos e componentes de teste; o manifesto rustls declara licença tripla. Não concluir que OpenSSL é obrigatório, nem que o binário final seja 100% Rust.
- Iced: os defaults do snapshot incluem wgpu, vello-cpu e outros recursos. Comparar configurações mínimas e backend CPU; não assumir que uma feature declarada garante funcionamento em hardware legado.
- Wasmtime: licença Cargo contém exceção LLVM; não reduzir a Apache-2.0 simples. [Workspace](https://github.com/bytecodealliance/wasmtime/blob/150776ea0b44aca413f97aa259968c9c7da83649/Cargo.toml) registra componentes Cranelift e MSRV 1.98.0.
- Symphonia: [workspace](https://github.com/pdeljanov/Symphonia/blob/a0fded45fa47152393f544ce1a65fa56c9b3a46a/Cargo.toml) declara MPL-2.0. Features de AAC/MP3 não integram os defaults observados; cobertura e patentes precisam de verificação separada.
- Metadados GitHub dos 15 candidatos indicaram repositórios não arquivados. Isso não constitui avaliação de manutenção, tempo de resposta a falhas ou maturidade.

### 13.3. Classificação de licenças (triagem, não parecer jurídico)

| Grupo | Candidatos | Ação antes de distribuição |
|---|---|---|
| MIT e alternativas permissivas | Boa, html5ever, wgpu, Tokio, hyper, Iced, rustls | Identificar opção escolhida, preservar textos e avisos e verificar dependências |
| BSD-3-Clause | tiny-skia | Preservar condições e avisos; não usar nomes para endosso |
| Apache-2.0 | cpal | Preservar licença, avisos aplicáveis e obrigações de redistribuição |
| Apache-2.0 WITH LLVM-exception | Wasmtime | Examinar texto e escopo da exceção, dependências e artefatos |
| Unicode-3.0 | ICU4X | Preservar termos dos componentes e verificar dados distribuídos |
| MPL-2.0 | Servo, Stylo, adblock-rust, Symphonia | Verificar obrigações de disponibilização do código coberto, incluindo modificações, e separação de arquivos |

MPL-2.0 não torna automaticamente todo o Nimbo MPL nem pode ser ignorada por o código próprio ser MIT/Apache. Manter rastreabilidade por componente e arquivo quando necessário. Licença do código próprio continua proposta, sem decisão unilateral. Listas de filtros, fontes, modelos, dados Unicode, codecs e ativos possuem condições próprias. Nenhuma licença foi aprovada definitivamente.

### 13.4. Gate Rust puro e cadeia de suprimentos

Definir três classificações distintas: código próprio Rust; dependência de build/teste (não necessariamente distribuída); código nativo ou assembly efetivamente incorporado/carregado no runtime. Chamadas a APIs nativas do sistema são fronteiras documentadas, não justificativa para embarcar um motor C++ inteiro. Não confundir crate escrita em Rust com cadeia transitiva integralmente Rust.

```mermaid
flowchart TD
    A[Candidato e revisão fixada] --> B[Licenças e avisos]
    B --> C[Versão publicada e toolchain suportada]
    C --> D[Resolver dependências por target e features]
    D --> E[Inventariar código nativo e artefatos]
    E --> F{Atende aos requisitos de licença e arquitetura}
    F -->|Não| G[Substituir ou rejeitar]
    F -->|Sim| H[Prova local e revisão de segurança]
    H --> I[Benchmark no hardware alvo]
    I --> J{Critérios demonstrados}
    J -->|Não| G
    J -->|Sim| K[ADR e aprovação explícita]
```

Procedimento futuro reproduzível: selecionar versão publicada ou justificar revisão; fixar lockfile; resolver a árvore de features para x86_64-pc-windows-msvc com cargo metadata e cargo tree; separar dependências normais, build, dev e condicionais; revisar build.rs, links, bibliotecas estáticas/dinâmicas, código vendorizado e binários distribuídos; gerar SBOM com licenças; revisar advisories com cargo audit e políticas com cargo deny; inspecionar artefato Windows e importar bibliotecas de sistema autorizadas; arquivar resultado, toolchain, hashes e exceções. Não executar scripts de dependências desconhecidas fora de ambiente de build isolado. Os comandos e ferramentas acima são plano de validação, não evidências produzidas.

### 13.5. Ordem proposta de provas (não aprovações)

| Prioridade | Prova | Candidatos iniciais | Aceite |
|---|---|---|---|
| P0 | UI independente em CPU | Iced em configuração mínima; comparar alternativa nativa | Janela, abas, foco, teclado, DPI; sem WebView |
| P0 | Rasterização software | tiny-skia | Renderizar fixtures 2D; qualidade e tempo de quadro |
| P0 | HTML | html5ever | Parser incremental, testes de conformidade |
| P0 | CSS | Stylo | Cascata e invalidação; inventário de bindings/dependências |
| P0 | JS | Boa | ECMAScript, microtarefas, GC e integração DOM local |
| P0 | Rede local | Tokio, hyper, rustls | Streaming, cancelamento, TLS válido e rejeição de certificados inválidos |
| P1 | Filtragem | adblock-rust | Cobertura, falsos positivos, memória e atualização de listas |
| P1 | Internacionalização | ICU4X | Idiomas, segmentação e integração Intl |
| P1 | GPU opcional | wgpu | Detectar capacidade e preservar fallback CPU |
| P1 | Áudio | Symphonia, cpal | Reprodução contínua, latência e uso de CPU |
| P2 | Wasm | Wasmtime | Semântica, integração JS, memória, overhead e segurança |

Servo é referência prioritária de arquitetura, não dependência de distribuição aprovada. A ausência de uma biblioteca adequada para uma capacidade exige desenvolver componente próprio ou manter a lacuna documentada, e não substituir por Chromium/WebView sem transparência.

### 13.6. Critérios de fechamento da etapa 1

| Gate | Evidência atual | Estado |
|---|---|---|
| G01 Inventário de alto nível | 50 áreas e módulos correspondentes | Parcialmente atendido: cobertura arquitetural inicial |
| G02 Revisão e rastreabilidade Chromium | SHA fixado, árvore/DEPS e manifestos selecionados | Parcial: grafo GN efetivo não resolvido |
| G03 Experiência e funcionalidades | Matrizes de requisitos das seções 10–12 | Parcial: captura visual e comportamento ainda não verificados |
| G04 Dependências Rust | 15 candidatos, 22 manifestos e licenças declaradas | Parcial: versões de release, lockfile e auditoria transitiva ausentes |
| G05 Licenças e ativos | Classificação preliminar por expressão Cargo | Pendente: textos e cadeia efetiva de distribuição |
| G06 Segurança e privacidade | Requisitos e fronteiras propostos | Pendente: modelo revisado e testes |
| G07 Hardware e desempenho | Protocolo de medição e fallback proposto | Pendente: ensaios físicos |
| G08 Plano de implementação | Provas priorizadas e critérios iniciais | Parcial: ADRs e testes executados ausentes |

O inventário não será declarado exaustivo ou validado apenas por volume de documentação. Próxima rodada: comparar lacunas não cobertas (layout, PDF, banco embarcado, URL, QUIC, áudio/vídeo e WebRTC), verificar versões publicadas e definir uma matriz de provas executáveis pequenas. O build completo do Chromium é investigação adicional, não requisito para copiar seu motor para o Nimbo.

### 13.7. Registro desta rodada

15 repositórios, 15 revisões rastreáveis, 22 manifestos Cargo, 1 fluxograma adicional, 11 provas priorizadas e 8 gates de fechamento. Uma chamada em lote excedeu o limite de execução; as consultas foram divididas em lotes menores e os 15 candidatos obtidos. Nenhuma compilação, teste de desempenho, leitura integral de licenças ou resolução transitiva foi executada. Nenhum arquivo ou branch adicional criado.

## 14. Sétima rodada — lacunas, releases e provas executáveis

**Estado:** triagem de 13 candidatos adicionais, com 13 revisões de pesquisa e 18 manifestos Cargo consultados (13 raízes e 5 crates internas). As informações abaixo são de manifestos fixados, exceto quando explicitamente indicadas como metadados. Não representam dependências instaladas ou benchmarks. A investigação continua no mesmo arquivo.

### 14.1. Candidatos complementares

| Candidato | Revisão/manifesto | Versão declarada | Licença declarada | Rust mínimo | Limite e prioridade |
|---|---|---|---|---|---|
| Taffy | [c74da34971](https://github.com/DioxusLabs/taffy/blob/c74da34971bf2dceb597dedb937e7dbbf83a96dc/Cargo.toml) | 0.17.0 | MIT | 1.85 | Flexbox/grid/bloco; não equivale ao layout completo da Web. |
| Parley | [72c8185224](https://github.com/linebender/parley/blob/72c81852240145492b47a1e3e26d4717bc616920/Cargo.toml) | 0.14.0 | Apache-2.0 OR MIT | 1.96 | Texto e fontes; fontique e feature system; integrar com CSS/DOM. |
| Vello | [237b71a3e0](https://github.com/linebender/vello/blob/237b71a3e096c648a704bae0c2608747e66e6f30/Cargo.toml) | 0.12.1 (workspace); vello_cpu 0.5.0 | Apache-2.0 OR MIT | 1.89 | Comparar CPU com tiny-skia; GPU não obrigatória. |
| Hayro | [ffac9c9968](https://github.com/LaurenzV/hayro/blob/ffac9c9968c9312f0ef272482383e7080e396534/hayro/Cargo.toml) | 0.10.0 | Apache-2.0 OR MIT | 1.92 | Renderização PDF; auditar fontes/CMaps embutidos, precisão e limites. |
| lopdf | [2f784093a6](https://github.com/J-F-Liu/lopdf/blob/2f784093a6e1dc4c5b569f9571b377b7feac2047/Cargo.toml) | 0.48.0 | MIT | 1.88 | Manipulação PDF; não é substituto para rasterização; rayon default. |
| pdf-rs | [bfb1525e78](https://github.com/pdf-rs/pdf/blob/bfb1525e789e18123cf0adff961636e43ed529ed/Cargo.toml) | Não confirmada | MIT (metadado GitHub) | Não confirmada | Alternativa de interpretação/manipulação; manifesto de workspace sem metadados da crate extraídos. |
| redb | [9203dbccaa](https://github.com/cberner/redb/blob/9203dbccaaf0021baab2898820f32888c4120197/Cargo.toml) | 5.0.1 | MIT OR Apache-2.0 | 1.90 | Banco chave-valor embarcado; provar integridade, quotas e desempenho. |
| url | [8bb36990f9](https://github.com/servo/rust-url/blob/8bb36990f93d10646cd2326b47ba8a8e747a6775/url/Cargo.toml) | 2.5.9 | MIT OR Apache-2.0 | 1.63 | Parser URL com IDNA; não substitui políticas de origem. |
| Quinn | [48ce7bba36](https://github.com/quinn-rs/quinn/blob/48ce7bba367f15082a99c066cf911a4cc115b35f/quinn/Cargo.toml) | 0.12.0 | MIT OR Apache-2.0 | 1.88.0 | QUIC; aws-lc-rs default e ring alternativo; auditoria nativa obrigatória. |
| h3 | [059daa9706](https://github.com/hyperium/h3/blob/059daa9706a43fed7d2d940b5c64403d0a19eb03/h3/Cargo.toml) | 0.0.9 | MIT | 1.74 | HTTP/3 sobre transporte QUIC; verificar integração e maturidade. |
| webrtc-rs | [cb0c6dcf39](https://github.com/webrtc-rs/webrtc/blob/cb0c6dcf395e577ba05911c4f8da5e15a1e3e3fb/Cargo.toml) | 0.21.4 | MIT/Apache-2.0 (grafia do manifesto) | Não confirmada | WebRTC; crypto-ring default; não fornece sozinho WebRTC do DOM nem codecs. |
| rav1d | [1cdd040654](https://github.com/memorysafety/rav1d/blob/1cdd04065421c51acf1900a5fbb03dcd4da344ed/Cargo.toml) | 1.1.1 | BSD-2-Clause | 1.85 | Decodificador AV1; asm default, NASM no manifesto; comparar sem asm. |
| rav1e | [31435de9d7](https://github.com/xiph/rav1e/blob/31435de9d76fddd38f6dcc31d4014574cebb2092/Cargo.toml) | 0.8.0 | BSD-2-Clause | 1.85.0 | Codificador AV1, não decodificador; asm/cc/nasm opcionais; prioridade posterior. |

O caminho inicialmente tentado para lopdf não existia e foi corrigido para J-F-Liu/lopdf, branch main. A leitura do manifesto de pdf-rs não identificou licença/versionamento de crate; manter avaliação em aberto. Hayro é um candidato de renderização, não promessa de paridade PDFium. A documentação do projeto [Hayro](https://github.com/LaurenzV/hayro) descreve interpretação e rasterização em Rust; testar com documentos próprios de referência. A [documentação rav1d](https://github.com/memorysafety/rav1d/blob/1cdd04065421c51acf1900a5fbb03dcd4da344ed/README.md) distingue configuração com rotinas Assembly de fallback Rust.

### 14.2. Releases publicadas verificadas

A API GitHub releases/latest retornou os seguintes registros não marcados como prerelease. Isso não garante que sejam a versão mais recente no registro Cargo, que estejam livres de vulnerabilidades, que o manifesto da branch seja igual ao da tag ou que o pacote seja adequado ao Nimbo. As tags em projetos multi-crate podem corresponder a componentes diferentes. Antes de criar lockfiles, confirmar versão publicada no registro de pacotes, manifesto da tag, integridade e requisitos do compilador.

| Projeto | Release GitHub observada | Publicação UTC | Decisão |
|---|---|---|---|
| Taffy | [v0.17.0](https://github.com/DioxusLabs/taffy/releases/tag/v0.17.0) | 2026-12-16 | Candidato a prova de layout |
| Hayro | [hayro-v0.10.0](https://github.com/LaurenzV/hayro/releases/tag/hayro-v0.10.0) | 2026-12-07 | Candidato a prova PDF |
| redb | [v5.0.1](https://github.com/cberner/redb/releases/tag/v5.0.1) | 2026-12-02 | Candidato a persistência |
| url | [v2.5.7](https://github.com/servo/rust-url/releases/tag/v2.5.7) | 2025-08-27 | Snapshot declara 2.5.9; não confundir |
| Quinn | [quinn-proto-0.11.19](https://github.com/quinn-rs/quinn/releases/tag/quinn-proto-0.11.19) | 2026-09-30 | Release de quinn-proto, não confirmação de quinn 0.12 |
| webrtc-rs | [v0.21.4](https://github.com/webrtc-rs/webrtc/releases/tag/v0.21.4) | 2026-12-14 | Prova posterior com revisão criptográfica |
| rav1d | [v1.1.0](https://github.com/memorysafety/rav1d/releases/tag/v1.1.0) | 2025-05-06 | Snapshot declara 1.1.1; testar versão publicada |
| Iced | [0.14.0](https://github.com/iced-rs/iced/releases/tag/0.14.0) | 2025-12-07 | Não herdar features de 0.15-dev sem verificar tag |
| Boa | [v0.22](https://github.com/boa-dev/boa/releases/tag/v0.22) | 2026-08-28 | Verificar manifesto/compilador da release |
| html5ever | [html5ever-v0.35.0](https://github.com/servo/html5ever/releases/tag/html5ever-v0.35.0) | 2025-07-02 | Snapshot declara 0.40.1; confirmar versão Cargo |

### 14.3. Arquitetura de escolhas: o que reutilizar e o que construir

| Área | Reutilização em avaliação | Responsabilidade própria que permanece |
|---|---|---|
| HTML | html5ever | DOM vivo, mutações, eventos e bindings |
| CSS | Stylo | Integração com DOM, ciclo de estilos, políticas e invalidação |
| Layout | Taffy, Parley | Formatação inline/bloco avançada, fragmentação, tabelas, SVG, semântica e integração CSS |
| Pintura | tiny-skia, vello_cpu | Display list, empilhamento, tiles, composição, integração com fontes |
| JS | Boa | Web IDL, event loop, workers, DOM e APIs Web |
| Wasm | Wasmtime | Semântica e integração WebAssembly com JS e navegador |
| URL e rede | url, Tokio, hyper, rustls; Quinn/h3 posteriormente | Fetch, CORS, cookies, partições, cache e políticas |
| Persistência | redb | Esquema, migração, quotas, histórico e separação de perfis |
| PDF | Hayro, lopdf ou pdf-rs | Interface, acessibilidade, impressão, isolamento e precisão |
| Áudio | Symphonia, cpal | Pipeline HTML media, sincronismo, controle e dispositivos |
| Vídeo | rav1d; rav1e posteriormente | Outros codecs, reprodução, sincronismo, captura e capacidades |
| Comunicação | webrtc-rs | Integração com navegador, dispositivos, permissões e sinalização |
| Filtragem | adblock-rust | Política nativa, atualização, interface e regressões |
| UI | Iced e alternativas nativas | Experiência Chrome-like, acessibilidade, componentes e integração de plataforma |

A ausência de um componente adequado não autoriza afirmar que o motor está completo. Paridade total com Blink permanece aberta. Suporte DRM, H.264/HEVC e outros codecs, WebGL/WebGPU, edição de PDF, extensões e Chrome Sync exigem decisões próprias. AV1 não representa toda a cobertura de vídeo; codificar e decodificar são capacidades diferentes.

### 14.4. Política de hardware e linguagem

O requisito é código próprio Rust e motor independente de Chromium/Electron. Para distribuição final, o inventário deve distinguir Rust, código nativo de terceiros, Assembly, ferramentas de build e APIs do SO. Assembly de otimização não será silenciosamente contado como Rust puro. Na prova rav1d, comparar configuração sem asm com a configuração upstream padrão e registrar se a diferença afeta o objetivo. Se houver necessidade de exceção de distribuição, ela deve ser apresentada ao mantenedor, não aprovada automaticamente. Não desabilitar criptografia, isolamento ou validação para cumprir um indicador de linguagem.

CPU de referência: i3-2120; não exigir extensões de instrução posteriores à CPU alvo. Validar binário genérico e detecção de recursos em runtime. GPU de referência: Intel HD 2000; o backend software precisa funcionar sem dependência de DX12/Vulkan ou de drivers modernos. Compatibilidade de compilador não é compatibilidade de CPU/GPU/SO. A base Windows exata e as versões de drivers precisam ser registradas na máquina de referência.

### 14.5. Matriz de provas de conceito executáveis

Provas pequenas, reproduzíveis, usando fixtures locais e sem navegação pública. Cada prova deve ter um pacote independente, lockfile verificável, comando de compilação e teste, saída esperada e registro de dependências. As provas são planejadas, não criadas nem executadas nesta rodada.

| ID | Prova | Candidato inicial | Saída mínima observável | Aceite |
|---|---|---|---|---|
| POC01 | Janela nativa CPU | Iced / alternativa nativa | Janela, abas, omnibox e comandos | Sem WebView; foco, teclado e redimensionamento |
| POC02 | Rasterização | tiny-skia / vello_cpu | Imagem PNG a partir de cena fixa | Comparar referência, tamanho e tempo |
| POC03 | Parser HTML | html5ever | Árvore serializada de fixture | Ordem, atributos, texto, HTML malformado |
| POC04 | Estilo computado | Stylo | Valores esperados em fixture CSS | Cascata, herança, especificidade |
| POC05 | Layout | Taffy + Parley | Retângulos e linhas de texto | Flex/grid/bloco; medidas esperadas; lacunas explícitas |
| POC06 | JS | Boa | Saída de scripts sintéticos | Expressões, exceções e microtarefas |
| POC07 | DOM e JS integrados | html5ever + Boa | Mudança de DOM com evento | Identidade de objetos, atualização e ordem observável |
| POC08 | URL | url | Normalização de conjunto de URLs sintéticas | UTF-8, IDNA, relativas e inválidas |
| POC09 | HTTP local | Tokio + hyper | Resposta de servidor local | Streaming, timeout e cancelamento |
| POC10 | TLS local | rustls com provedor em avaliação | Resultado de conexão de teste | Certificado válido aceito, inválido rejeitado |
| POC11 | Persistência | redb | Dados mantidos após reiniciar | Transações e recuperação; perfis sintéticos isolados |
| POC12 | Filtragem | adblock-rust | Resultado de lista de regras sintéticas | Bloquear anúncios de fixture, preservar recurso legítimo |
| POC13 | PDF | Hayro | Imagem de página de referência | Geometria, fontes, escala, erro e orçamento |
| POC14 | Áudio | Symphonia + cpal | Reprodução de fixture autorizada | Sem interrupção indevida; registrar formato e CPU |
| POC15 | AV1 | rav1d | Quadros decodificados de fixture | Integridade visual, tempo, configuração asm auditada |
| POC16 | Wasm | Wasmtime | Resultado de módulo local mínimo | Semântica e limites; sem pressupor integração JS |
| POC17 | Pressão de memória | Core/Adaptive próprio | Decisão registrada por cenário | Preservar aba ativa e áudio; não misturar perfis |
| POC18 | Acessibilidade | UI e adaptador nativo | Árvore semântica e ações de teclado | Leitor de tela/Windows; sem falsa alegação de suporte |
| POC19 | HTTP/3 | Quinn + h3 | Requisição e resposta locais | Interoperabilidade e política TLS preservada |
| POC20 | WebRTC | webrtc-rs | Comunicação local autorizada de teste | Estados, encerramento e permissões; sem dados reais |

Ordem: POC01–03 e POC08/11 podem ser investigadas independentemente; POC04–05 dependem do modelo DOM/estilo; POC07 depende de POC03/06; POC10 depende do modelo de criptografia; POC19 depende de POC09/10; POC17 deve usar métricas válidas antes de escolher políticas. POC18 começa junto com POC01. POC20 é posterior à infraestrutura de permissões e mídia. O primeiro executável de laboratório deve ser identificado como protótipo local e não como navegador pronto para a Internet.

```mermaid
flowchart TD
    F[Fixtures e critérios de aceite] --> U[UI nativa e acessibilidade]
    F --> R[HTML CSS layout e pintura]
    F --> J[JavaScript]
    F --> N[Rede local e persistência]
    R --> INT[Integração DOM e JS]
    J --> INT
    U --> LOCAL[Protótipo integrado local]
    INT --> LOCAL
    N --> LOCAL
    LOCAL --> BENCH[Benchmarks e testes físicos]
    BENCH --> GATE{Segurança e conformidade validadas}
    GATE -->|Não| FIX[Correções e novas provas]
    FIX --> BENCH
    GATE -->|Sim| REVIEW[Revisão para próxima fase]
```

### 14.6. Critérios de passagem para implementação experimental

1. Fixar versões publicadas e toolchain efetivamente disponíveis, não copiar versões da branch por conveniência.
2. Criar workspace e provas em isolamento, com dependências mínimas e sem tráfego externo durante testes.
3. Definir licença do código próprio com mantenedor e verificar textos/avisos das dependências antes de redistribuir.
4. Gerar evidência de build e resolução transitiva; separar dependências nativas por alvo.
5. Definir aceite por capacidade e registrar falhas com honestidade; preservar segurança e privacidade.
6. Produzir um protótipo local compilável antes de divulgar qualquer executável de navegador. A versão de laboratório não recebe credenciais reais.
7. Usar a branch dev somente quando começar implementação; não criar branch por prova.

### 14.7. Registro e próximo passo

Total acumulado de candidatos com revisões registradas: 28 (15 anteriores e 13 adicionais). Nesta rodada, 18 manifestos Cargo, 10 registros de releases, 20 provas propostas, 1 fluxograma. Nenhuma compilação ou teste foi executado. A escolha de versões estáveis, resolução efetiva Cargo e licenças integrais permanecem em aberto. A triagem arquitetural está suficientemente detalhada para organizar protótipos, sem declarar encerrada a auditoria de segurança ou o grafo completo. Próximo passo: consolidar matriz de rastreabilidade dos 50 subsistemas, corrigir lacunas de requisitos, verificar ambiente de compilação e transformar os primeiros POCs em código de laboratório conforme os gates. Não criar arquivos de documentação redundantes nem branches adicionais nesta rodada.

## 15. Oitava rodada — início da implementação experimental

A investigação arquitetural da etapa 1 continua parcial; os gates G02–G08 não foram fechados. Para não prolongar indefinidamente o planejamento, foi iniciado um núcleo de laboratório independente, sem dependências externas e sem acesso à rede. A branch dev foi criada a partir de main após a contagem completa de branches. O limite máximo de três continua vigente; validation ainda não é necessária. A implementação não foi promovida a main.

### 15.1. Artefatos

| Arquivo | Responsabilidade |
|---|---|
| [Cargo.toml](../../Cargo.toml) | Workspace, Rust 1.85 mínimo proposto, edição 2021 |
| [Cargo.lock](../../Cargo.lock) | Lockfile provisório escrito manualmente, ainda não verificado pelo Cargo |
| [crates/nimbo-core/Cargo.toml](../../crates/nimbo-core/Cargo.toml) | Crate sem dependências externas, alvo nimbo-lab |
| [crates/nimbo-core/src/lib.rs](../../crates/nimbo-core/src/lib.rs) | Modelo de abas, histórico, atividade e elegibilidade preliminar |
| [crates/nimbo-core/src/main.rs](../../crates/nimbo-core/src/main.rs) | Demonstração por terminal, sem renderização |
| [.gitignore](../../.gitignore) | Exclusão de artefatos de build e arquivos de ambiente |

O primeiro código foi publicado no [commit b1a7bd7](https://github.com/eron233/Nimbo/commit/b1a7bd7c9ff34702d43b4909fa9259e9bc87a9d4). A implementação utiliza apenas a biblioteca padrão do Rust, proíbe unsafe no código próprio e não contém funções de rede, autenticação, acesso a perfis de outros navegadores ou persistência. Identificadores de aba são locais à instância de Session; não constituem uma fronteira de segurança entre perfis. Limites temporários do laboratório: 256 abas por instância, 128 entradas de histórico por aba e identificadores de fixture com até 128 bytes. Esses números são escolhas de projeto reversíveis, não limites definitivos do navegador.

### 15.2. Rastreabilidade inicial e testes

| Referência | Implementação experimental | Evidência de código, ainda não testada |
|---|---|---|
| C01/C02/C22, N01 | Session e TabId | Abrir, ativar, fechar, seleção adjacente e IDs não reutilizados dentro da instância |
| C02, N03 | Histórico por aba | Voltar, avançar, truncar histórico futuro e limitar entradas |
| C04, POC01 | Estado pinned | Metadado de fixação; sem ordenação visual ou UI |
| C36, POC17 | Activity e eligible_for_discard | Regra conservadora protege aba ativa, fixada, áudio, chamadas, download e formulário |
| C18, N06 | Instâncias independentes | Separação lógica em memória; não é isolamento de segurança nem armazenamento |

Foram escritos 13 testes unitários: sessão vazia; criação/ativação; fechar aba inativa; seleção após fechar aba ativa; não reutilizar ID; voltar/avançar; descartar histórico futuro; limite de histórico; rejeitar fixture inválida sem mutação; limite de abas; proteção de aba ativa/fixada; proteção por atividade; independência de instâncias. Nenhum foi executado nesta rodada. A elegibilidade não realiza congelamento, descarte real, medição de memória nem recuperação. O histórico armazena identificadores sintéticos, não páginas web.

### 15.3. Verificação do ambiente

Consultas a PATH e diretórios de instalação não encontraram cargo, rustc ou rustup. O acesso a static.rust-lang.org falhou na resolução de DNS no ambiente de trabalho. Não foi possível compilar ou instalar a toolchain. Não foi configurado CI remoto, não foram executados benchmarks e não há binário Windows. Nenhum resultado de teste foi inventado. O README em dev contém os comandos planejados:

- cargo test --workspace --locked --offline
- cargo run --locked --offline --bin nimbo-lab
- cargo build --release --locked --offline --bin nimbo-lab

A saída esperada em Windows, se compilada, é nimbo-lab.exe: programa de terminal para validar o estado de abas. Não deve ser divulgado como Nimbo.exe. Antes de promoção, verificar o lockfile e o build em ambiente Rust disponível, executar todos os testes e registrar resultados. Após isso, iniciar POC01 (interface nativa), POC02 (rasterização) e POC03 (parser HTML), respeitando a política de dependências da seção 13 e as restrições de hardware. Nenhuma licença de terceiros foi incorporada. A licença do código próprio permanece proposta; não publicar release até resolução.

## 16. Nona rodada — ciclo de navegação e primeira compilação validada

### 16.1. Implementação

O núcleo ganhou NavigationId e PendingNavigation, com identificadores monotônicos locais à sessão e destino sintético separado do documento confirmado. As operações start_navigation, redirect_navigation, finish_navigation e cancel_navigation permitem exercitar o contrato N02. Somente a conclusão da solicitação pendente atual adiciona o destino final ao histórico. Uma nova navegação substitui a anterior; eventos atrasados são rejeitados. Voltar/avançar quando efetivamente alteram o histórico e commit imediato invalidam a navegação pendente. Fechar a aba impede conclusão tardia. O limite provisório de redirecionamentos é 20; uma tentativa excedente retorna erro sem alterar o último destino aceito, cabendo ao chamador cancelar. Uma aba com solicitação pendente não é elegível para descarte.

O identificador é local à Session, não uma credencial, autorização ou fronteira de isolamento. Não há eventos IPC, transporte HTTP, renderer, acesso externo ou controle real de memória. O programa nimbo-lab demonstra a sequência de navegação local e a proteção por atividade.

### 16.2. Evidências de validação

A máquina de trabalho ainda não oferece cargo/rustc/rustup nem resolução de DNS para distribuição do Rust. Para superar o bloqueio, foi criada a rotina [.github/workflows/rust-lab.yml](../../.github/workflows/rust-lab.yml), com Rust 1.85.1 fixado, runners Windows e Linux, permissão de leitura e checkout fixado por commit. Os comandos Cargo usam --locked --offline. A instalação da toolchain e checkout utilizam a rede do runner; o programa testado não realiza navegação externa.

Commit de código validado: [ec2d792](https://github.com/eron233/Nimbo/commit/ec2d7925e74b2cca1aa75e8c8075ba47a63b332c).
Execução: [50569010682](https://github.com/eron233/Nimbo/actions/runs/50569010682).
Logs consultados: Linux job 156036320542; Windows job 156036320907.

| Etapa | Linux | Windows |
|---|---|---|
| cargo test --workspace --locked --offline | 23 passaram, 0 falharam, 0 ignorados | 23 passaram, 0 falharam, 0 ignorados |
| cargo run --locked --offline --bin nimbo-lab | Sucesso | Sucesso |
| cargo build --release --locked --offline --bin nimbo-lab | Sucesso | Sucesso |

Os logs confirmaram o texto Nimbo laboratory: offline tab model only e audio tab discard candidate=false em ambos os ambientes. O lockfile provisório foi aceito pelo Cargo 1.85.1 no modo locked/offline. São 23 casos distintos executados em duas plataformas, não 46 casos diferentes. Os runners não equivalem ao hardware físico i3-2120 e Intel HD 2000; tempos de compilação não são benchmarks de navegação. Nenhum artefato foi publicado para download. O binário Windows compilado é nimbo-lab.exe, demonstração de terminal, não Nimbo.exe.

### 16.3. Testes novos e próximos gates

Dez casos adicionados: confirmação única, cadeia de redirects, cancelamento com histórico futuro, rejeição de eventos superados, distinção entre abas, limite de redirects, validação de fixture, histórico que invalida pendência, fechamento com conclusão tardia, proteção contra descarte durante navegação. Todos passaram nos dois runners.

O núcleo permanece em dev; não promover a main automaticamente. O próximo pacote é o protótipo de interface nativa (POC01/18), seguido da rasterização por CPU e parser HTML, com auditoria de dependências e validação de hardware. O primeiro build de laboratório não fecha os gates da etapa 1 nem substitui o modelo de ameaças. Não existe navegador público funcional.

## 17. Décima rodada — janela nativa experimental (POC01)

A implementação inicial usa controles Win32 diretamente, sem WebView, Chromium, Electron, wgpu ou crates externas. Esta é uma decisão reversível de laboratório: comparar posteriormente com kits gráficos Rust auditados. Não é ainda a aparência definitiva do Chrome, nem a aprovação de uma arquitetura de UI final.

- [Modelo de comandos desktop](../../crates/nimbo-core/src/desktop.rs): código Rust seguro, ligado a Session, com seis testes adicionais.
- [Adaptador Win32](../../crates/nimbo-core/src/bin/nimbo-desktop.rs): criação de janela, controles nativos, mensagens e loop de eventos. FFI explicitamente confinada ao módulo Windows; o núcleo continua proibindo unsafe.
- Faixa horizontal de abas, botões de criação/fechamento, voltar/avançar, páginas locais Documents/About, endereço somente leitura, indicador de laboratório offline e reorganização dos controles ao redimensionar.
- O modelo preserva conteúdo local por aba, evita duplicação de histórico por seleção repetida do mesmo destino e abre uma nova aba ao fechar a última.
- O executável Windows tem um modo --smoke que cria a janela e os controles sem exibi-los, exercita comandos do callback e verifica contagem de abas e texto do endereço. Isso não substitui inspeção visual, teste de cliques reais, acessibilidade, IME, DPI ou hardware antigo.
- Fontes primárias: [criação de janela Win32](https://learn.microsoft.com/en-us/windows/win32/learnwin32/creating-a-window), [controle de abas](https://learn.microsoft.com/en-us/windows/win32/controls/create-a-tab-control-in-the-main-window), [TCITEMW](https://learn.microsoft.com/en-us/windows/win32/api/commctrl/ns-commctrl-tcitemw), [TCN_SELCHANGE](https://learn.microsoft.com/en-us/windows/win32/Controls/tcn-selchange).
- A dependência de APIs de sistema user32, gdi32, kernel32 e comctl32 é explícita. O uso de FFI exige revisão de ABI, validade de ponteiros e comportamento de reentrada. Não há código de terceiros vendorizado nem novos pacotes Cargo.
- A UI Windows usa controles do sistema, não o pipeline web nem um rasterizador próprio. Em Linux, o alvo desktop apenas informa que Windows é a plataforma inicial.
- O workflow agora compila ambos os binários e executa smoke nativo no runner Windows. [Execução vinculada](https://github.com/eron233/Nimbo/actions/runs/50569601636), commit f7f022ba7d531b406c3a11820773031bae5da41e.
- Resultado confirmado nos logs: 29 testes unitários aprovados em Windows e Linux (58 execuções, nenhum erro); ambos os builds release aprovados. Smoke Windows aprovado (job 156038201623, mensagem Nimbo native Windows smoke: passed); Linux job 156038201865 com smoke Windows corretamente ignorado. O smoke verifica a janela oculta, comandos e controles, não a aparência nem o uso manual. Nenhum executável distribuído, nenhum site acessível. Não promover à main sem validação.

## 18. Décima primeira rodada — rasterização por CPU (POC02)

### 18.1. Implementação

O módulo [raster.rs](../../crates/nimbo-core/src/raster.rs) implementa uma superfície de pixels opaca 32-bit BGRX (valor numérico 0x00RRGGBB), comandos de limpeza e preenchimento de retângulos, composição alfa sobre a superfície, recorte antes de acesso ao buffer e ordenação de pintura. A aritmética de coordenadas usa i64 para acomodar entradas extremas sem overflow. O núcleo permanece sem unsafe e sem dependências Cargo externas.

A alocação é limitada a 4.194.304 pixels (16 MiB de dados de pixels por superfície, excluindo overhead), com dimensão máxima de 4096 por lado e tratamento de falha de reserva. Estes limites de laboratório não são metas de consumo total do navegador. A cena sintética utiliza cores distintas por página local e não interpreta HTML, CSS, imagens ou fontes.

O [adaptador Win32](../../crates/nimbo-core/src/bin/nimbo-desktop.rs) utiliza WM_PAINT e StretchDIBits para transferir a superfície Rust para a janela, com preview limitado a 1920 por 1080. A rasterização acontece quando a janela precisa ser repintada, sem loop contínuo. A interface conserva a descrição textual nativa. Ainda não há cache de superfícies ou regiões sujas específicas: a repintura pode recriar o buffer. Avaliar reutilização e invalidação incremental após medição.

### 18.2. Testes

Dez casos novos: dimensões inválidas, limpeza e limites de pixels, preenchimento semiaberto, recorte negativo/direita/inferior, coordenadas extremas, transparência nula e área vazia, mistura alfa, ordem de pintura, determinismo e distinção das cenas, superfície mínima.

O smoke Windows adicional cria um DIB em memória, transfere a cena com StretchDIBits e verifica via GetPixel duas cores esperadas. Isso valida a transferência de pixels real no adaptador GDI, não equivale à inspeção visual de uma janela visível ou a um benchmark.

Commit de código: [ef64e6b](https://github.com/eron233/Nimbo/commit/ef64e6be086b5be979b87961fa6135f968778c3f). [CI](https://github.com/eron233/Nimbo/actions/runs/50569871881). Resultado confirmado nos logs: 39 testes unitários aprovados em cada plataforma, zero falhas e zero ignorados; builds release aprovados. Linux job 156039059746; Windows job 156039059953. O Windows registrou Nimbo CPU raster to Win32 DIB: passed e Nimbo native Windows smoke: passed. São 78 execuções de 39 casos distintos, além do smoke nativo. Não houve inspeção visual ou benchmark físico.

### 18.3. Lacunas e próximo passo

A prova implementa apenas retângulos opacos/translúcidos, sem curvas, texto rasterizado, transformações, antialiasing, cor avançada ou composição multiprocesso. Não é um motor gráfico completo. O candidato tiny-skia e alternativas permanecem sujeitos à comparação. Próximo pacote: parser HTML de laboratório e representação documental, preferencialmente avaliar a integração de html5ever com dependências auditadas; integrar layout simples sem prometer conformidade web. A branch dev permanece experimental. Não há navegação externa ou artefato distribuído.

## 19. Décima segunda rodada — documento DOM e parser de laboratório (POC03 parcial)

### 19.1. Implementação e decisões

O módulo [dom.rs](../../crates/nimbo-core/src/dom.rs) introduz uma arena de nós com identificadores locais ao documento, raiz, elementos, texto, atributos, pais e filhos em ordem. O parser aceita um subconjunto de marcação balanceada usado exclusivamente em páginas sintéticas incorporadas ao programa. Suporta 15 nomes de elementos (html, body, main, section, div, h1, h2, p, span, strong, em, ul, ol, li, br), atributos id/class/title com valores entre aspas, comentários, Unicode e cinco entidades nomeadas. Rejeita elementos e atributos fora desse subconjunto e erros de sintaxe sem tentar recuperação HTML5. Espaços isolados são omitidos nesta prova; a projeção textual não equivale a innerText.

Limites provisórios: 64 KiB de entrada, 4096 nós incluindo a raiz, 64 elementos contêineres aninhados; teto defensivo de 16 atributos por elemento (na gramática atual somente três nomes distintos são permitidos). Não recebe documentos de sites nem arquivos externos. Não executa JavaScript, não interpreta CSS e não resolve URLs. **Não é sanitizador, parser HTML5 conforme WHATWG nem fronteira de segurança.** Identificadores não possuem validade entre documentos.

Escolhi um parser restrito escrito em Rust sem novas dependências para demonstrar o pipeline no ambiente já validado. html5ever permanece candidato para a implementação HTML5 completa; não expandir esta gramática de laboratório como substituto automático de um parser conforme padrões.

### 19.2. Integração

- desktop.rs obtém o texto exibido na janela a partir da árvore do documento, não de strings de apresentação independentes.
- raster.rs usa a quantidade de blocos h1/h2/p/li para definir linhas geométricas do preview, mantendo as cores das fixtures.
- O adaptador Win32 verifica também o texto real do controle nativo após navegar entre documentos.
- A cena por CPU continua sendo uma representação geométrica, não pintura de glifos, layout CSS ou renderização fiel de HTML. O texto continua desenhado pelo controle nativo do Windows.
- Nenhum recurso remoto, segredo ou dado real é utilizado.

```mermaid
flowchart LR
  F[HTML sintético incorporado] --> P[Parser restrito]
  P --> D[Arena DOM]
  D --> T[Projeção de texto]
  D --> B[Contagem de blocos]
  T --> W[Controle nativo]
  B --> R[Rasterização CPU]
  R --> G[GDI Win32]
```

### 19.3. Validação

Foram escritos 12 testes novos: árvore e ordem, atributos, entidades/Unicode, comentários/quebras, sintaxe e nesting inválidos, marcação não suportada, limites de entrada/profundidade/nós, fixtures incorporadas, documento vazio, projeção de texto e efeito do número de blocos sobre o raster. O smoke nativo foi expandido para verificar o texto do documento. Total esperado: 51 testes unitários por plataforma.

Commit de código: [b684495](https://github.com/eron233/Nimbo/commit/b6844958d1e911730698915c9345266d9cdfcac2). [Execução CI](https://github.com/eron233/Nimbo/actions/runs/50570933454). Resultado confirmado nos logs: 51 testes unitários aprovados em cada plataforma (102 execuções, zero falhas e zero ignorados), builds otimizados aprovados. Windows job 156042461177 registrou Nimbo CPU raster to Win32 DIB: passed, Nimbo DOM to native text: passed e Nimbo native Windows smoke: passed. Linux job 156042461378 aprovado; smoke Win32 corretamente ignorado. Não houve WPT, inspeção visual ou teste no hardware antigo.

Próxima implementação: estilos e layout de blocos local, com distinção entre contratos experimentais e conformidade CSS. A seleção de html5ever, a auditoria transitiva, o modelo de segurança, a compatibilidade real com hardware antigo e as provas WPT continuam em aberto. Sem publicação de binário ou promoção para main.

## 20. Décima terceira rodada — estilos computados e layout de blocos (POC04/05 parciais)

O módulo [style.rs](../../crates/nimbo-core/src/style.rs) interpreta um subconjunto CSS deliberadamente restrito. Seletores simples por tag, classe ou ID; precedência por propriedade, especificidade ID > classe > tag e ordem de origem para empates. A cor é herdada, enquanto dimensões, margem, preenchimento, visibilidade e fundo são reinicializados em cada elemento. Sete propriedades: color, background-color, width, min-height, margin, padding e display (block/none). Cores hexadecimais RGB de seis dígitos, fundo transparent, largura auto e comprimentos inteiros não negativos em px. Sem seletores compostos, combinadores, comentários CSS, porcentagens, !important, variáveis, recursos externos ou recuperação de erros. Limites: 16 KiB de folha, 128 regras, 32 declarações por regra e 4096 px por comprimento.

O módulo [layout.rs](../../crates/nimbo-core/src/layout.rs) percorre a arena DOM e calcula fluxo vertical, caixas aninhadas, largura limitada pelo pai, margem uniforme sem colapso, padding e altura mínima. A largura experimental representa a caixa externa sem margem (não a semântica CSS padrão). Subárvores display:none não geram geometria. A cor herdada define barras de texto de largura aproximada por número de caracteres; a ordem de pintura preserva fundos atrás de descendentes. Não há composição de texto inline, quebra de linha automática, fontes, flexbox, grid, scroll, box-sizing CSS completo ou posicionamento avançado. O texto nativo exibido separadamente no laboratório ainda não é afetado por CSS; a visibilidade e o estilo aplicam-se somente ao preview rasterizado.

O [renderizador](../../crates/nimbo-core/src/raster.rs) substitui as posições fixas anteriores por comandos derivados do DOM e do estilo. O adaptador Windows valida três cores de pixels reais no DIB (fundo, título e parágrafo). A CPU continua executando o pipeline sem GPU moderna obrigatória; não houve teste físico nem medição de memória. Nenhuma dependência Cargo acrescentada. Stylo e Taffy continuam candidatos para capacidades completas; o código experimental não substitui conformidade web.

```mermaid
flowchart LR
  H[Markup local] --> D[DOM]
  C[Folha CSS local] --> S[Estilo computado]
  D --> S
  S --> L[Fluxo vertical de caixas]
  L --> P[Lista de pintura]
  P --> R[Raster CPU]
  R --> W[Win32 DIB]
```

Validação: sete testes de estilo, sete de layout e um de integração raster novos, total esperado de 66 casos distintos por plataforma. Commit de código [83a6538](https://github.com/eron233/Nimbo/commit/83a653802283217205796b6823e2f31f2842c044). [Execução CI](https://github.com/eron233/Nimbo/actions/runs/50574869955). Resultado confirmado: 66 testes unitários aprovados em cada plataforma (132 execuções, zero falhas e zero ignorados), builds release aprovados. Linux job 156054870145 e Windows job 156054870339. Windows registrou Nimbo CPU raster to Win32 DIB: passed, Nimbo CSS layout to Win32 pixels: passed, Nimbo DOM to native text: passed e Nimbo native Windows smoke: passed. Sem benchmark ou WPT.

Próximo pacote: texto rasterizado (fontes e métricas) e integração do texto com estilos e layout, evitando a duplicação de conteúdo nativo e preview. Depois, avaliar parser HTML5, layout de conformidade e JavaScript conforme os gates. Sem navegação externa, release ou promoção para main.

## 21. Décima quarta rodada — fonte bitmap, métricas e quebra de linhas

O módulo [font.rs](../../crates/nimbo-core/src/font.rs) introduz um alfabeto bitmap 5x7 original de laboratório: A–Z, números, espaço e pontuação selecionada. Letras ASCII minúsculas são desenhadas como maiúsculas; caracteres não suportados exibem um glifo de substituição visível. O texto original no DOM não é alterado. Não há suporte completo a Unicode, acentos, shaping, kerning, bidi, ligaduras, fontes TrueType/OpenType ou antialiasing. Nenhuma fonte de terceiros foi incorporada.

Métricas discretas: glifo de 5x7, avanço de 6 e altura de linha de 10, multiplicados por escala inteira de 1–4. [style.rs](../../crates/nimbo-core/src/style.rs) adiciona font-size restrito a 7/14/21/28 px, com herança e precedência. O layout calcula a capacidade de cada linha pela largura disponível, quebra por palavras, divide palavras longas e colapsa espaços por nó textual. Não implementa composição inline entre nós, quebra Unicode conforme padrões nem rolagem. O texto é representado por comandos Glyph posicionados em vez de barras geométricas. O rasterizador desenha os bits de cada glifo com recorte, escala e mistura alfa. As páginas locais usam escala 2 e parágrafos de contraste mais alto.

A janela Win32 mantém temporariamente a projeção de texto nativo como referência, além do conteúdo rasterizado. A prova não elimina ainda a duplicação de texto, não garante acessibilidade e não permite concluir qualidade visual. O smoke Windows verifica pixels de tinta e de espaço entre traços, além das cores CSS e dos testes anteriores. Nenhuma dependência externa do Cargo foi adicionada. Parley, fontes de sistema e componentes Rust de shaping/rasterização completos continuam candidatos sujeitos a auditoria.

Validação: cinco novos testes de fonte e quebra, um de tamanho/herança, um de layout e três de rasterização, total esperado 76 casos distintos por plataforma. Commit de código [72421dd](https://github.com/eron233/Nimbo/commit/72421dd4e13e29c494ebf7e543bd20faf2ee3b55), [CI](https://github.com/eron233/Nimbo/actions/runs/50575642207). Resultado confirmado: 76 testes unitários aprovados em cada plataforma, zero falhas e zero ignorados (152 execuções), builds release aprovados. Linux job 156057292188; Windows job 156057292442. Windows registrou Nimbo bitmap glyphs to Win32 pixels: passed, juntamente com os smokes de rasterização, CSS, DOM e janela nativa. Sem inspeção visual, WPT ou benchmark físico.

Próximo pacote: avaliar integração de um motor JavaScript real em Rust, com versão publicada e cadeia de dependências revisada; executar scripts locais isolados e estabelecer contrato com o DOM antes de ampliar capacidades. Permanecem pendentes conformidade HTML/CSS, fontes completas, interface visual refinada, segurança e benchmarks no hardware alvo. Sem navegação externa, distribuição ou promoção para main.

## 22. Décima quinta rodada — laboratório ECMAScript e mutação DOM (POC06/07)

### Seleção experimental e fronteiras

O pacote publicado [boa_engine 0.22.0](https://docs.rs/crate/boa_engine/0.22.0/source/Cargo.toml) declara Rust 1.91.0 mínimo, edição 2024 e licença Unlicense OR MIT; não corresponde ao MSRV observado na branch de desenvolvimento upstream na seção 13. A prova fixa exatamente 0.22.0, desativa features padrão e usa uma toolchain experimental separada Rust 1.100.1. A versão do núcleo permanece 1.85.1. O [manifesto isolado](../../experiments/js/Cargo.toml) possui workspace próprio; a biblioteca Boa não foi acrescentada ao lockfile nem aos executáveis principais do Nimbo. A escolha é reversível e não constitui aprovação de distribuição.

Consulta preliminar a [RustSec](https://rustsec.org/advisories/RUSTSEC-2024-0444.html) identificou um aviso histórico de disponibilidade do Boa. Uma consulta pontual não substitui cargo audit, inventário de licenças, código nativo e cadeia transitiva efetivamente resolvida. A CI de pesquisa registra o lockfile e a árvore de dependências, mas ainda não aprova as dependências nem prova pureza Rust. Não rodar scripts de origem externa.

### Implementação

- [dom.rs](../../crates/nimbo-core/src/dom.rs): replace_simple_text altera somente um filho textual já existente de um elemento com ID único. Rejeita alvo ausente, ambíguo, complexo, texto com NUL ou acima de 4096 bytes e orçamento textual total acima de 64 KiB. A mutação não interpreta HTML, não cria novos nós e preserva a árvore.
- [experiments/js/src/lib.rs](../../experiments/js/src/lib.rs): Context novo por script local fixo; limites de iterações de loop, recursão e pilha, sem APIs de rede, arquivos ou DOM registradas pelo host. Estes limites não são limite global de tempo/memória nem sandbox de segurança.
- O resultado primitivo string da expressão ECMAScript é validado pelo host e aplicado como texto literal ao nó status. A nova árvore passa por CSS, layout e rasterização, produzindo uma superfície diferente da original.
- O laboratório não fornece document.getElementById, eventos, microtarefas ou bindings Web IDL. O DOM não é acessível diretamente ao JavaScript; a alteração é mediada pelo Rust. Nenhum código remoto, entrada arbitrária, integração com a janela ou navegação externa.

```mermaid
flowchart LR
    A[Script incorporado] --> B[Boa experimental]
    B --> C[Resultado textual]
    C --> D[Validação pelo host Rust]
    D --> E[Mutação limitada do DOM local]
    E --> F[CSS e layout]
    F --> G[Pixels CPU]
```

### Validação

Núcleo: três casos novos de mutação, 79 testes aprovados por plataforma, zero falhas/ignorados e builds otimizados aprovados. [CI do núcleo](https://github.com/eron233/Nimbo/actions/runs/50576008670), commit c93674ef6c7483f72df1a00f38ca6fad2f17c737. Jobs Linux 156058447976 e Windows 156058448273; smoke nativo Windows aprovado. O commit validado antecede a criação do pacote JS.

Experimento: sete casos escritos (aritmética/closures, exceções, limite de loop, contextos independentes, ausência de bindings de host, mutação e pixels). [CI JavaScript](https://github.com/eron233/Nimbo/actions/runs/50576064216), commit f72d85923af495242b519b918d71df20b266802e. Resultado confirmado na rodada seguinte: sete testes aprovados em cada plataforma, zero falhas e zero ignorados. Linux job 156058613796 e Windows job 156058614043. Os lockfiles gerados separadamente foram comparados e eram idênticos; a resolução foi versionada na seção 23.

Próximo gate: fixar a resolução experimental, verificar licenças e dependências, avaliar conformidade Test262 e processo isolado com orçamento real de memória/tempo, então projetar bindings e eventos DOM. Manter o núcleo principal independente até aprovação. Sem release ou promoção.

## 23. Décima sexta rodada — lockfile e eventos JavaScript persistentes

### Dependências e validação anterior

A execução [50576064216](https://github.com/eron233/Nimbo/actions/runs/50576064216) aprovou os sete testes ECMAScript em Windows e Linux. Os logs completos dos jobs 156058613796 e 156058614043 continham o Cargo.lock gerado pelo Cargo; após remover apenas timestamps e normalizar finais de linha, os dois arquivos eram idênticos. O [lockfile experimental](../../experiments/js/Cargo.lock) foi publicado no commit [febe71f](https://github.com/eron233/Nimbo/commit/febe71f31f824a112f9845438c58324f3a943a64). Contém 137 entradas de pacote (135 do registro, duas locais). Isso inclui dependências de plataformas distintas e não equivale a 135 bibliotecas efetivamente embarcadas em cada binário. Na triagem nominal foram encontrados libc e windows-link; a ausência de outros nomes comuns de FFI não prova inexistência de código nativo.

O workflow [js-lab.yml](../../.github/workflows/js-lab.yml) exige agora o lockfile versionado, faz fetch --locked e executa metadata, tree e testes com --locked --offline. A CI registra nome, versão, expressão de licença, links e presença de custom-build por pacote. A inspeção automática de metadados é triagem, não aprovação de licenças, auditoria de advisories ou prova de ausência de código nativo. Toolchain experimental 1.100.1 continua separada do núcleo 1.85.1.

### Eventos locais

[EventLab](../../experiments/js/src/lib.rs) mantém contexto Boa e documento por instância. Uma função JS incorporada mantém contador em closure; o host despacha somente dois eventos sintéticos tipados Increment e Reset, sem interpolação de código. A resposta string precisa coincidir com o estado esperado pelo Rust antes de substituir texto literal no único nó status. O estado de um documento não é compartilhado entre instâncias. Limite de 1000 eventos por instância, adicional aos limites da VM. Falha, exceção ou resposta inesperada preserva o estado DOM/contador do host e retira o contexto de uso; efeitos internos JS não são revertidos. O método surface recalcula a imagem de 240x100 com CSS e layout a partir da árvore atual. Reset restaura os pixels iniciais.

Ainda não há document.getElementById, EventTarget, propagação, captura, bubbling, microtarefas, entrada real de mouse/teclado, código remoto, integração com a janela ou sandbox de processo. A API é restrita a fixtures; não expor a scripts não confiáveis. A renderização é recalculada integralmente, sem invalidação incremental.

Foram adicionados seis casos: persistência e reset, independência de contextos, alteração e restauração de pixels, resposta inválida, exceção de handler e orçamento de eventos. Total esperado: 13 testes JS, além dos 79 do núcleo já aprovados. Código no commit [a4f4d4b](https://github.com/eron233/Nimbo/commit/a4f4d4b4425bdf98ba53e32c2a8a97acff4174d6). [CI de eventos](https://github.com/eron233/Nimbo/actions/runs/50576353344) e [CI com inventário](https://github.com/eron233/Nimbo/actions/runs/50576369445) com resultado confirmado na CI de inventário: 13 testes JS aprovados por plataforma, zero falhas, jobs 156059553862 e 156059554133.

Próximos gates: verificar a resolução congelada e inventário gerado pela CI, examinar licenças e advisories, planejar isolamento real e bindings limitados de DOM. O núcleo e os binários principais continuam sem dependências externas Cargo. Sem novas branches, release, navegação externa ou promoção a main.

## 24. Décima sétima rodada — bindings nativos de DOM e triagem de dependências

A CI com lockfile da seção 23 confirmou 13 testes JavaScript em cada plataforma. O inventário Cargo retornou 137 pacotes nas duas plataformas, incluindo dois locais sem licença definida. Há 17 pacotes com custom-build, nenhum com campo links preenchido. Isso não demonstra ausência de código nativo; revisar fontes e artefatos. Expressões de licença dos 135 pacotes externos: MIT (16), MIT OR Apache-2.0 (64), Apache-2.0 OR MIT (19), Unlicense OR MIT (10), Zlib OR Apache-2.0 OR MIT (2), Zlib (1), Unicode-3.0 (18), BSD-3-Clause OR MIT OR Apache-2.0 (2), MIT OR Apache-2.0 OR LGPL-2.1-or-later (1, r-efi), Apache-2.0 OR BSL-1.0 (1, ryu-js), (MIT OR Apache-2.0) AND Unicode-3.0 (1, unicode-ident). As alternativas OR não são obrigações cumulativas; AND requer análise dos dois conjuntos de termos. Não houve revisão dos textos integrais, advisories ou seleção jurídica de licenças.

O núcleo ganhou simple_text e um resolvedor compartilhado para leitura/escrita de um único filho textual de elemento com ID único. Os dois novos testes passaram em ambos os sistemas: 81 casos por plataforma, builds e smoke Windows aprovados. [CI](https://github.com/eron233/Nimbo/actions/runs/50579124154), jobs 156068088728 e 156068088902.

O laboratório [bridge.rs](../../experiments/js/src/bridge.rs) registra duas funções nativas Rust via API Boa 0.22 Context::register_global_builtin_callable: nimboGetText(id) e nimboSetText(id,value). Usa Context::insert_data/get_data com estado Rust por contexto, sem unsafe e sem ponteiros brutos. Referência da API: https://docs.rs/boa_engine/0.22.0/boa_engine/context/struct.Context.html. Valida tipos primitivos, quantidade de argumentos, UTF-16 convertível, NUL, tamanho de IDs/valores e orçamento de 32 chamadas válidas à ponte por avaliação. Não há coerção de objetos JS no host. Cada execução de script incorporado utiliza contexto novo e cópia de trabalho do documento. Sucesso confirma a cópia; exceção não capturada descarta a cópia, preservando o documento original. Não é uma transação sobre efeitos externos ou APIs web completas. Erros capturados pelo próprio script não necessariamente abortam uma avaliação. O laboratório expõe somente ações tipadas Increment/Reset, sem API pública para scripts arbitrários. Renderiza o DOM atualizado via pipeline existente.

Oito casos novos verificam leitura/escrita, pixels e reset, independência, rollback por exceção, tipos e alvos inválidos, orçamento, literal em vez de HTML e tamanho máximo. Total esperado JS: 21. [Commit](https://github.com/eron233/Nimbo/commit/f71f825436438d815b701d0810b741a352f26e72), [CI](https://github.com/eron233/Nimbo/actions/runs/50579160579); resultado confirmado: 21 testes JavaScript aprovados em cada plataforma, zero falhas e zero ignorados (jobs 156068204748 e 156068205838).

Não implementa document.getElementById, objetos Element, EventTarget, ciclo de microtarefas, isolamento de processos, sandbox, limites globais de recursos ou acesso a páginas externas. As cópias de documento são deliberadamente simples e exigem medição antes de otimização. Próxima prioridade: verificar a CI e introduzir um processo de laboratório separado com protocolo estritamente limitado e testes de encerramento; isso não equivale a sandbox de segurança. Preservar o núcleo sem Boa e não distribuir executáveis como navegador.

## 25. Décima oitava rodada — supervisor e processo JavaScript separado

A rodada anterior terminou com 21 testes JavaScript aprovados em Windows e Linux, confirmados pelos logs da CI 50579160579. O núcleo tinha 81 casos aprovados em cada plataforma. A primeira separação de processos desta rodada é uma prova de laboratório para execução de ações fixas, não um sandbox.

### Contrato e implementação

- [worker.rs](../../crates/nimbo-core/src/worker.rs): supervisor Rust sem dependências externas; aceita caminho absoluto confiável do executável e lote tipado de 1–32 ações Increment/Reset. Não usa shell, entrada de scripts ou nomes de programas provenientes de documentos.
- [nimbo-js-worker.rs](../../experiments/js/src/bin/nimbo-js-worker.rs): executável independente no workspace Boa. Cria documento local novo, executa ações incorporadas via ponte DOM e retorna somente o contador validado.
- Protocolo de resposta NJS1: quatro bytes de identificação seguidos de contador u32 little-endian. Comprimento exatamente oito bytes; o supervisor valida o resultado esperado do lote. Não transporta HTML arbitrário, ponteiros, arquivos, credenciais, URLs ou dados de perfis.
- stdin/stderr descartados e stdout limitado a nove bytes lidos (um excedente detecta resposta inválida). O supervisor verifica saída, prazo e formato; solicita encerramento e aguarda o filho em caso de timeout. Prazo máximo de 10 segundos, incluindo tentativa de spawn; spawn e operações de encerramento do SO podem bloquear além do prazo. A thread de leitura pressupõe worker confiável sem descendentes que mantenham o pipe aberto.
- Cada lote usa um processo novo; não há estado compartilhado, fila concorrente, cache ou renderer persistente. A UI ainda não chama este supervisor. O worker herda as permissões/ambiente da conta e não possui AppContainer, token restrito, Job Object, limites de memória, política de rede/arquivos ou isolamento de árvore de processos. Não executar código remoto ou não confiável.

```mermaid
flowchart LR
  H[Supervisor Rust] -->|Ações locais tipadas| W[Processo Boa separado]
  W --> D[DOM de laboratório]
  D -->|Resposta NJS1| H
  H --> V[Validar prazo formato e contador]
  V -->|Falha ou timeout| E[Rejeitar e encerrar filho]
```

### Validação

Quatro casos novos no núcleo: ações e reset, limite de lote, formato/valor da resposta, caminho relativo rejeitado. Seis testes de integração no workspace JS: execução real do filho, estado novo por processo, prazo zero seguido de recuperação, executável ausente, ação inválida rejeitada pelo worker e orçamento de prazo. Total esperado: 85 testes do núcleo, 21 testes unitários JavaScript e seis integrações de processo. A validação anterior não inclui esses testes novos.

[Commit do supervisor](https://github.com/eron233/Nimbo/commit/d089adc34f46bc56213458098a61eb22aa788bd7), [CI núcleo](https://github.com/eron233/Nimbo/actions/runs/50579549200). [Commit das integrações](https://github.com/eron233/Nimbo/commit/35640634c4500579c1427d6c8f08b53417ed51e3), [CI JavaScript](https://github.com/eron233/Nimbo/actions/runs/50579572788). Resultado confirmado: 85 testes do núcleo aprovados em cada plataforma (jobs 156069416187 e 156069416374); 21 testes unitários JS e seis integrações de processo aprovados em cada plataforma (jobs 156069490380 e 156069490553), zero falhas/ignorados. Total de 112 casos distintos.

### Próxima prioridade

Validar o novo código, revisar o modelo de ameaças de processo e estudar mecanismos de isolamento do Windows, limites de recursos e autenticação de IPC. Não conectar a execução a páginas externas até os gates mínimos de segurança. O processo por lote tem custo de inicialização não medido; nenhuma promessa de economia de memória. Nenhuma dependência nova ou promoção a main.

## 26. Décima nona rodada — política de recursos Windows

A validação da seção 25 terminou com 112 casos distintos aprovados em cada plataforma. Nesta rodada, o worker Boa recebeu controle de recursos do Windows anterior à execução de scripts locais.

### Implementação

[windows_limits.rs](../../experiments/js/src/windows_limits.rs) contém a FFI Win32 isolada do núcleo e da biblioteca JS, ambos ainda proibindo unsafe. O worker cria um Job Object anônimo, não herdável, configura JOB_OBJECT_LIMIT_ACTIVE_PROCESS (1) e JOB_OBJECT_LIMIT_PROCESS_MEMORY (256 MiB de memória virtual comprometida por processo), associa a si próprio e confirma associação e configuração via IsProcessInJob e QueryInformationJobObject. Só depois inicializa DOM/Boa. Se a API falhar ou os limites retornados divergirem, o worker termina sem resposta de sucesso. O handle é mantido pelo guard durante a execução e fechado ao sair. Não usa KILL_ON_JOB_CLOSE, pois o job é criado pelo próprio processo. O supervisor anterior continua responsável por prazo e encerramento do filho. A execução Linux não instala essa política Windows.

Fontes primárias Microsoft: [limites básicos](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-jobobject_basic_limit_information), [limites estendidos](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_extended_limit_information), [associação](https://learn.microsoft.com/windows/win32/api/jobapi2/nf-jobapi2-assignprocesstojobobject), [consulta](https://learn.microsoft.com/windows/win32/api/jobapi2/nf-jobapi2-queryinformationjobobject) e [jobs aninhados](https://learn.microsoft.com/windows/win32/procthread/nested-jobs).

O teto de 256 MiB é escolha provisória de proteção, não consumo medido, reserva ou meta de RAM do navegador. Não limita memória residente diretamente. Não há teste de pressão artificial de memória ou benchmark físico; a CI verifica tamanho/layout x64 das estruturas FFI e a aplicação/consulta dos limites pelo próprio worker antes de cada resposta válida. Alocações anteriores à associação não são examinadas retroativamente. A política ainda não protege arquivos, rede, identidade, token, acesso a outros processos ou IPC contra código comprometido; o worker continua com permissões da conta. Job Objects não substituem AppContainer/token restrito e lançamento protegido pelo supervisor. A janela principal ainda não usa este processo. Se o ambiente não aceitar a associação (inclusive restrições de job preexistente), falhar fechado em vez de remover limites.

### Validação

Dois testes de integração novos em ambas as plataformas: lote máximo de 32 ações, rejeição de 33 ações diretamente no worker. Um teste Windows x64 adicional de ABI. Total esperado: 85 testes do núcleo (já aprovados), 21 testes JS, oito integrações de processo e um teste específico de ABI Windows. [Commit do worker](https://github.com/eron233/Nimbo/commit/6c3e3d57475ff23c210d7e3159f4931fd9521dfa), [commit dos testes](https://github.com/eron233/Nimbo/commit/f0c94b5d04b376f4574997ea0d6632533e8eee87), [CI](https://github.com/eron233/Nimbo/actions/runs/50640816422). Resultado confirmado nos logs da CI: 21 testes JS e oito integrações em cada plataforma; teste adicional de ABI Windows aprovado (jobs 156260400722 e 156260401055). Com os 85 casos anteriores do núcleo: 114 casos Linux e 115 Windows, zero falhas.

Próximos gates: validar o resultado, revisar lançamento pelo supervisor com política anterior à execução, controle de árvore de processos e sandbox de privilégios (arquivos/rede), além de limite de memória no Linux. Nenhuma navegação externa, distribuição ou promoção para main. Sem novas dependências Cargo.

## 27. Vigésima rodada — prova de restrição de privilégios AppContainer

A rodada anterior confirmou os limites de Job Object no worker Windows: todos os oito testes de integração, 21 testes JS e um teste ABI Windows passaram. Núcleo: 85 casos previamente aprovados por plataforma.

### Escolha e implementação

AppContainer Win32 é o candidato inicial de isolamento de privilégios para Windows 10 x64, mantendo a arquitetura independente de APIs recentes exclusivas do Windows 11. A documentação Microsoft descreve criação de perfil, SECURITY_CAPABILITIES e lançamento por atributos de processo: https://learn.microsoft.com/windows/win32/secauthz/implementing-an-appcontainer e https://learn.microsoft.com/windows/win32/secauthz/appcontainer-isolation. A prova usa o AppContainer convencional, não LPAC.

O binário [nimbo-sandbox-probe.rs](../../experiments/js/src/bin/nimbo-sandbox-probe.rs) é exclusivamente experimental e separado do worker Boa. Cria uma pasta descartável com cópia do próprio executável e um arquivo sintético, cria identidade AppContainer exclusiva sem capabilities solicitadas e concede leitura/execução apenas dessa identidade à pasta de lançamento. Não altera ACLs de arquivos existentes, configurações de firewall ou exceções de loopback. Usa CreateProcessW com STARTUPINFOEX e SECURITY_CAPABILITIES, sem herança de handles e com ambiente mínimo SystemRoot. O processo pai aguarda até dez segundos, solicita encerramento se necessário e tenta limpar perfil e pasta ao sair (limpeza best effort, ainda não auditada).

O teste exige que o processo filho confirme TokenIsAppContainer, receba PermissionDenied ao ler e abrir para escrita o arquivo sentinela fora da pasta autorizada e receba PermissionDenied ao conectar ao listener TCP loopback criado pelo pai. O pai comprova antes que consegue ler o arquivo e conectar ao listener, para evitar falsos positivos por alvo inexistente. Sem servidor externo, documentos reais ou navegação. Nenhum segredo é transmitido. O processo filho tem acesso aos recursos que as ACLs do Windows ou seu próprio perfil permitirem; a prova não certifica bloqueio de todo o sistema de arquivos, todos os protocolos ou outros canais IPC.

### Validação e limites

[Commit](https://github.com/eron233/Nimbo/commit/720852e08953beb2994cd6565bf49835d3fd62ad) adiciona a etapa Windows obrigatória de execução da prova na CI JavaScript. [CI](https://github.com/eron233/Nimbo/actions/runs/50685103397). Resultado: 21 testes JS, oito integrações e teste ABI Windows passaram; a prova AppContainer falhou em CreateProcessW com erro 203 (ERROR_ENVVAR_NOT_FOUND), antes de iniciar o filho. Linux aprovado. Não houve evidência de bloqueio de leitura, escrita ou TCP nesta execução. O Linux apenas compila a variante sem implementação; não há política equivalente nessa plataforma. Nenhuma nova dependência Cargo; FFI confinada ao binário de prova.

Próximo gate: confirmar a CI, revisar limpeza/ACLs e unir AppContainer e Job Object ao lançamento do worker real supervisionado, com IPC autenticado e handles mínimos. Até lá o worker Boa original continua com privilégios da conta e restrição de recursos apenas no Windows. Não liberar scripts externos, distribuição ou promoção à main. Não declarar sandbox completo nem compatibilidade comprovada no hardware Windows 10 alvo.

## 28. Vigésima primeira rodada — correção do lançamento AppContainer

O erro 203 da rodada anterior ocorreu antes da execução do filho. A documentação Microsoft descreve o perfil AppContainer acessível por LOCALAPPDATA (https://learn.microsoft.com/pt-br/windows/win32/secauthz/implementing-an-appcontainer) e o formato do bloco de ambiente UTF-16 de CreateProcessW (https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw). O bloco anterior continha somente SystemRoot; ausência de variáveis necessárias ao perfil é uma hipótese verificável, não causa comprovada.

A correção em [nimbo-sandbox-probe.rs](../../experiments/js/src/bin/nimbo-sandbox-probe.rs) constrói um bloco explícito e ordenado com LOCALAPPDATA, SystemDrive, SystemRoot e USERPROFILE, entradas terminadas em NUL e terminador duplo. Rejeita valores ausentes, vazios ou com NUL. Não herda o ambiente completo, não transmite credenciais e não relaxa capabilities, ACLs ou firewall. As variáveis de perfil contêm caminhos locais e não são impressas. Dois testes unitários Windows verificam a lista permitida, ordenação, terminadores e rejeição de variáveis ausentes/vazias. A prova de isolamento continua obrigatória na CI e não é ignorada diante de falha.

[Commit](https://github.com/eron233/Nimbo/commit/88e476c241df61cae21775172667cf7f81e23e0c), [CI](https://github.com/eron233/Nimbo/actions/runs/50689172977). Resultado: 21 testes JS, oito integrações, um teste ABI e os dois novos testes de ambiente passaram no Windows (job 156412163558). Linux aprovado (job 156412163877). O lançamento AppContainer ocorreu e o filho chegou à verificação TCP (código 15 antigo). Portanto token e negativas de leitura/escrita do arquivo sentinela passaram; a prova de rede não passou. Não se sabe pelo código antigo se a conexão ocorreu, expirou ou recebeu outro erro. A integração com o worker Boa permanece bloqueada até a prova independente passar. Nenhuma nova dependência ou alteração na branch main.

## 29. Vigésima segunda rodada — diagnóstico verificável da restrição TCP

A correção de ambiente permitiu executar o AppContainer. A falha migrou do lançamento (erro 203) para a última etapa de teste TCP. A sequência do filho demonstra a confirmação do token e a rejeição de leitura e abertura para escrita do arquivo sintético. Não há prova de isolamento geral dos arquivos nem da rede.

A prova agora distingue conexão bem-sucedida (falha), negação explícita de permissão (sucesso), timeout, conexão recusada e erro inesperado (inconclusivos, falha da CI). A classificação usa os códigos Winsock 10013, 10060 e 10061 e os tipos correspondentes de io::Error. Referência: https://learn.microsoft.com/pt-br/windows/win32/winsock/windows-sockets-error-codes-2. Não se aceita timeout como prova de autorização negada. O listener local fica ativo; o pai estabelece e drena uma conexão de controle antes do lançamento, verifica ausência de conexão enfileirada após o filho e estabelece um segundo controle positivo. A etapa informa separadamente a evidência de token/arquivo e rede. Não adiciona capabilities, regras de firewall ou exceções de loopback.

Um teste unitário Windows adicional verifica os cinco resultados da classificação. [Commit final](https://github.com/eron233/Nimbo/commit/68a271bc921ae6c07cb571f616570956267e6d9b), [CI](https://github.com/eron233/Nimbo/actions/runs/50690131948). Resultado ainda não confirmado. Total anterior: 117 casos distintos aprovados no Windows e 114 no Linux; novo teste de classificação ainda não contabilizado. A integração com o worker real continua bloqueada até a prova de rede passar. Nenhuma nova dependência ou liberação de navegação.


## 30. Matriz de rastreabilidade da Lista 1 — C01 a C50

**Base auditada:** [Nimbo `c46f87d`](https://github.com/eron233/Nimbo/tree/c46f87d7cee2d50bde4ba6fa274fa08bd2413d21). A coluna Nimbo aponta para a implementação atual, não para os nomes de crates planejados da seção 2. **Laboratório** = fixture/recorte offline; **Parcial** = parte do contrato presente, sem paridade; **Pendente** = capacidade não comprovada; **Excluído** = decisão de produto. Validamos que os 50 IDs correspondem à seção 2 e que todos os caminhos do código existem nessa revisão.

| ID | Situação | Evidência Nimbo | Limite / lacuna |
|---|---|---|---|
| C01 | Parcial | [`lib.rs`](../../crates/nimbo-core/src/lib.rs), [`bin/nimbo-desktop.rs`](../../crates/nimbo-core/src/bin/nimbo-desktop.rs) | Sessão e janela Win32 local; falta ciclo de vida completo. |
| C02 | Parcial | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Navegação pendente e histórico em memória; faltam páginas reais e coordenação de frames. |
| C03 | Laboratório | [`worker.rs`](../../crates/nimbo-core/src/worker.rs), [`bin/nimbo-js-worker.rs`](../../experiments/js/src/bin/nimbo-js-worker.rs) | Processo para ações fixas; não é um renderizador por site. |
| C04 | Parcial | [`desktop.rs`](../../crates/nimbo-core/src/desktop.rs), [`bin/nimbo-desktop.rs`](../../crates/nimbo-core/src/bin/nimbo-desktop.rs) | Controles Win32, barra editável offline e favoritos sintéticos; sem paridade visual ou de interação. |
| C05 | Laboratório | [`dom.rs`](../../crates/nimbo-core/src/dom.rs), [`style.rs`](../../crates/nimbo-core/src/style.rs), [`layout.rs`](../../crates/nimbo-core/src/layout.rs), [`raster.rs`](../../crates/nimbo-core/src/raster.rs) | HTML/CSS/DOM sintéticos e limitados, sem conformidade web. |
| C06 | Laboratório | [`font.rs`](../../crates/nimbo-core/src/font.rs), [`raster.rs`](../../crates/nimbo-core/src/raster.rs) | Glifos bitmap e quebra de linhas, sem fontes/shaping completos. |
| C07 | Laboratório | [`lib.rs`](../../experiments/js/src/lib.rs), [`bridge.rs`](../../experiments/js/src/bridge.rs) | Boa com ações e fixtures fixas; sem páginas, DOM web ou isolamento validado. |
| C08 | Pendente | — | Sem runtime Wasm identificado. |
| C09 | Laboratório | [`layout.rs`](../../crates/nimbo-core/src/layout.rs), [`raster.rs`](../../crates/nimbo-core/src/raster.rs), [`bin/nimbo-desktop.rs`](../../crates/nimbo-core/src/bin/nimbo-desktop.rs) | Desenho e apresentação por CPU; sem composição GPU ou superfícies independentes. |
| C10 | Laboratório | [`raster.rs`](../../crates/nimbo-core/src/raster.rs), [`font.rs`](../../crates/nimbo-core/src/font.rs) | Recorte, mistura e glifos; sem vetores, imagens ou fontes completas. |
| C11 | Pendente | — | HTTP, DNS, transporte seguro, cookies e proxy planejados. |
| C12 | Pendente | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Alvos internos e fixtures não são parsing/normalização WHATWG URL. |
| C13 | Laboratório | [`worker.rs`](../../crates/nimbo-core/src/worker.rs), [`bin/nimbo-js-worker.rs`](../../experiments/js/src/bin/nimbo-js-worker.rs) | Lote tipado e resposta NJS1; não é um canal geral do renderizador. |
| C14 | Parcial, bloqueado | [`windows_limits.rs`](../../experiments/js/src/windows_limits.rs), [`bin/nimbo-sandbox-probe.rs`](../../experiments/js/src/bin/nimbo-sandbox-probe.rs) | Limites de recursos e prova AppContainer separada; rede não aprovada e worker real não integrado. |
| C15 | Pendente | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Sessão em memória não demonstra fronteiras por origem ou armazenamento particionado. |
| C16 | Pendente | — | Sem decisão, persistência ou revogação de permissão por site. |
| C17 | Pendente | — | Sem aplicação de política de conteúdo por site. |
| C18 | Parcial | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Instâncias de sessão em memória independentes; não são perfis persistentes. |
| C19 | Pendente | — | Sem esquema, migração ou armazenamento de preferências. |
| C20 | Parcial | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Histórico por aba; faltam busca, exclusão e persistência por perfil. |
| C21 | Laboratório parcial | [Modelo](../../crates/nimbo-core/src/desktop.rs), [janela](../../crates/nimbo-core/src/bin/nimbo-desktop.rs) | Três destinos internos em memória; sem perfis, persistência, importação ou sincronização. |
| C22 | Parcial | [`lib.rs`](../../crates/nimbo-core/src/lib.rs), [`desktop.rs`](../../crates/nimbo-core/src/desktop.rs) | Abas vivas em memória; sem reabrir sessão após falha/reinício. |
| C23 | Pendente | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Indicador de transferência impede descarte; não gerencia download. |
| C24 | Pendente | — | Cofre não implementado; importação somente por interfaces autorizadas. |
| C25 | Pendente | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Indicador de formulário não salvo não implementa autofill. |
| C26 | Pendente | — | Sem importador ou prova em perfil sintético. |
| C27 | Pendente | — | Sincronização optativa proposta; sem integração com Chrome Sync. |
| C28 | Pendente | — | Sem manifesto, permissões ou ciclo de vida de extensão comprovados. |
| C29 | Pendente | [`desktop.rs`](../../crates/nimbo-core/src/desktop.rs) | Controles e fixtures locais não demonstram roteamento de páginas internas. |
| C30 | Pendente | — | Sem pipeline de mídia nem controle de dispositivos. |
| C31 | Pendente | — | Sem chamada WebRTC ou provas de dispositivos. |
| C32 | Pendente | — | Sem parsing ou visualização de PDF; laboratório limitado a HTML. |
| C33 | Pendente | — | Sem renderização de impressão, prévia ou saída para o sistema. |
| C34 | Pendente | [`bin/nimbo-desktop.rs`](../../crates/nimbo-core/src/bin/nimbo-desktop.rs) | Controles nativos não comprovam árvore acessível ou uso de leitor de tela. |
| C35 | Pendente | — | Sem inspetor, protocolo ou frontend DevTools. |
| C36 | Parcial | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Critérios de elegibilidade para descarte; sem orçamento adaptativo, descarte real ou medição. |
| C37 | Pendente | — | Sem veredito de reputação para página/download. |
| C38 | Pendente | — | Sem atualização, pacotes e reversão validados. |
| C39 | Excluído / planejado | [`worker.rs`](../../crates/nimbo-core/src/worker.rs) | Telemetria comportamental excluída; erros locais não comprovam inventário de egressos. |
| C40 | Excluído | — | Sem equivalente intencional de métricas ligadas à navegação. |
| C41 | Excluído / pendente | — | Publicidade, perfil e atribuição excluídos; bloqueador nativo ainda pendente. |
| C42 | Pendente | [`lib.rs`](../../crates/nimbo-core/src/lib.rs) | Sem conta obrigatória por desenho; não demonstra perfil persistente nem login web. |
| C43 | Parcial | [`Cargo.toml`](../../Cargo.toml), [`.github/workflows/rust-lab.yml`](../../.github/workflows/rust-lab.yml), [`.github/workflows/js-lab.yml`](../../.github/workflows/js-lab.yml) | Workspaces separados e automação de laboratório; não é build de distribuição. |
| C44 | Parcial | [`Cargo.lock`](../../Cargo.lock), [`experiments/js/Cargo.lock`](../../experiments/js/Cargo.lock) | Resolução fixada nos dois workspaces; sem inventário e auditoria completos de distribuição. |
| C45 | Parcial | [`.github/workflows/rust-lab.yml`](../../.github/workflows/rust-lab.yml), [`.github/workflows/js-lab.yml`](../../.github/workflows/js-lab.yml), [`experiments/js/tests/worker_process.rs`](../../experiments/js/tests/worker_process.rs) | Fixtures e regressões de laboratório; sem WPT/Test262 representativos. |
| C46 | Pendente | [`bin/nimbo-desktop.rs`](../../crates/nimbo-core/src/bin/nimbo-desktop.rs) | Controles Win32 não dão acesso a sensores, WebUSB ou dispositivos. |
| C47 | Parcial | [`desktop.rs`](../../crates/nimbo-core/src/desktop.rs), [`bin/nimbo-desktop.rs`](../../crates/nimbo-core/src/bin/nimbo-desktop.rs) | Barra editável para três destinos internos, com Go e Enter; sem pesquisa, sugestões ou navegação externa. |
| C48 | Pendente | — | Sem política administrativa persistente, esquema ou precedência. |
| C49 | Pendente | — | Tradução a pedido ainda sem integração. |
| C50 | Parcial | [`worker.rs`](../../crates/nimbo-core/src/worker.rs) | Trata saída, protocolo e prazo do filho; não restaura sessão nem tem relator de falhas. |

**Validação reproduzida.** Em Linux x86-64, no SHA auditado, Rust 1.98.1: `cargo test --workspace --locked` (85 testes) e `cargo test --manifest-path experiments/js/Cargo.toml --locked` (21 unitários JS + 8 integrações de processo). Foram 114 casos, zero falhas. `cargo run --locked -p nimbo-core --bin nimbo-lab` abriu a demonstração de console offline e mostrou duas abas, navegação de histórico e exclusão de descarte para aba com áudio. Não foi repetido o smoke gráfico Windows.

**Proveniência do Windows.** A [CI do laboratório JS](https://github.com/eron233/Nimbo/actions/runs/50690131948) é de `68a271b`; a diferença até a base auditada é só documental. O job Linux passou. No Windows, a etapa de fixtures passou, mas a etapa obrigatória AppContainer terminou em falha; não inferir a classificação TCP nem estender as provas anteriores de arquivo/token ao worker real. G06 segue aberto.

**Dependências e checkout.** No laboratório JS, `cargo metadata --locked --offline --filter-platform` após a resolução congelada por plataforma identificou 133 pacotes no grafo Windows x64 (131 de registro; 16 com script de build) e 134 no Linux x86-64 (132 de registro; 17 com script de build), incluindo as duas crates locais. Em ambos, nenhum pacote declarou `links`. Isso não prova que não há código nativo nem lista o que será distribuído; a auditoria de licenças continua aberta. A API da árvore recursiva Chromium do SHA fixado retornou 57.308 entradas e `truncated=true`; não é checkout nem inventário integral. O próximo passo é obter a árvore sem truncamento e separar alvos reais de build, runtime e teste.

**Fechamento:** matriz de trabalho consolidada; Lista 1 ainda aberta. Faltam o checkout/grafo resolvido, a auditoria transitiva e a instalação de referência com provas visuais e medições. Nada foi publicado como navegador ou promovido a `main`.

## 31. Provas parciais para fechar a Lista 1

### Árvore integral, não checkout integral

Dois fetches rasos com `--filter=blob:none` (Gitiles oficial e espelho GitHub) confirmaram o commit `2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8` e a árvore `5fc526ef1d8366e43bc9fbb01c685d43e8a1b2e6`. `git ls-tree -rtz FETCH_HEAD` retornou o mesmo manifesto byte a byte nas duas origens: 573.684 caminhos, incluindo 526.180 blobs referenciados, 47.241 diretórios e 263 gitlinks; SHA-256 do manifesto `8db6c2dc22bc7ba6c33628b36e3bc0b48a1074d54805a1000bfc74eaa5df431e`. A listagem resolve o truncamento observado antes e não materializa o conteúdo dos blobs ou os repositórios DEPS. O item conjunto árvore + checkout permanece aberto.

### Arestas GN declaradas adicionais

Todos os manifestos abaixo pertencem à revisão fixada. `deps`/`public_deps` são relações declaradas para montagem do alvo; `data_deps` não prova uso no produto; alvos `testonly` não contam como distribuição. Uma condição Windows declarada não demonstra que se tornou ativa em um build.

| Alvo / arquivo | Evidência direta | Limite |
|---|---|---|
| [`paint`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/cc/paint/BUILD.gn#L144-L161) | Skia/skcms e geometria públicos; gfx_skia e animação declarados. | Sem resolver configuração. |
| [`gfx`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/gfx/BUILD.gn#L183-L215) | Skia, ICU, geometria e codec. | [Dados/pak e libpng de teste](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/gfx/BUILD.gn#L924-L933) não são prova de runtime. |
| [`events_base`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/events/BUILD.gn#L181-L197) | Conversor DOM, tipos e geometria. | Não mede processamento de eventos. |
| [`display`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/display/BUILD.gn#L123-L153) | Gfx, color_space e DXGI Mojom condicional do Windows. | O suporte de teste está separado. |
| [`base` de UI](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/base/BUILD.gn#L471-L513) | Skia/color/gfx públicos; ICU, clipboard e dragdrop declarados. | Não comprova paridade. |
| [`language_tag`/`unicodestring`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/base/i18n/BUILD.gn#L37-L48) | Abstrações de tags/Unicode referenciam base, alvos internos e ICU. | Alvos de teste são separados. |

### Triagem reproduzível dos arquivos publicados

Com Python 3.11+ e o cache do Cargo já populado, execute `python tools/audit_lab_crates.py --cache CAMINHO_DO_CACHE`; repita `--cache` se houver mais de uma pasta. [O script](../../tools/audit_lab_crates.py) não usa rede nem extrai arquivos no disco. [Três testes](../../tools/test_audit_lab_crates.py) passaram: checksum e aviso presente, expressão composta preservada sem aviso, e erro explícito para arquivo ausente ou alterado. Na execução real, os 135 pacotes externos do lock JS conferiram com SHA-256 e declararam licença, com 11 expressões distintas. Não se escolheu uma licença para os casos OR nem se descartou a obrigação AND.

Foram encontrados dez arquivos publicados sem nome de aviso reconhecido: sete crates da Boa 0.22.0, small_btree, tag_ptr e r-efi. As nove da família Boa possuem textos de licença nas revisões [337a3668](https://github.com/boa-dev/boa/tree/337a3668a0dc86dd401ea20906e782249a64a228) e [ad8739f5](https://github.com/boa-dev/boa/tree/ad8739f5e0b51d20faf7a2cce98afa5c40121438). r-efi não aparece nos dois grafos x86-64 da seção 30. Isso reduz a lacuna de origem dos textos; não monta NOTICE, resolve obrigações de distribuição nem audita binários ou todo o Chromium.

### Fluxos de interface e plano de medição

A matriz usa a [referência oficial de atalhos Chrome no Windows](https://support.google.com/chrome/answer/157179). A [CI histórica do laboratório Win32](https://github.com/eron233/Nimbo/actions/runs/50579549200) usa comandos de controles, não prova teclas físicas, leitor de tela, DPI, captura visual nem fluidez.

| Fluxo | Referência de aceite | Nimbo |
|---|---|---|
| Abrir/fechar aba | Ctrl+T/Ctrl+W, foco e fechamento da aba correta | Botões locais no smoke; a última aba tem comportamento próprio. |
| Trocar aba | Ctrl+Tab, preserva o conteúdo e o histórico | Modelo e seleção Win32; teclado não provado. |
| Reabrir/fixar/grupo | Reabrir na ordem; fixação e grupos visíveis | Somente metadado de fixação no núcleo. |
| Endereço | Ctrl+L, edição e navegação confirmada | Campo só leitura com páginas sintéticas. |
| Voltar/avançar | Destino e histórico por aba | Botões e fixture no smoke; sem site real. |
| Recarregar | Documento atual sem duplicar histórico | Não demonstrado. |
| Histórico/downloads | Registros em telas separadas | Histórico local por aba, sem telas completas. |
| Favoritos | Criar e reabrir localmente sem conta | Não demonstrado. |
| Menu e acessibilidade | Foco, navegação de teclado e retorno | Não demonstrado. |
| Janela e redimensionamento | Outra janela independente; controles acomodados | Layout Win32, sem paridade multi-janela/DPI provada. |

**Régua para reduzir consumo sem cortar funcionalidade.** No Windows x64 i3-2120/8 GB/Intel HD 2000, anotar versão do SO, driver, SSD, alimentação, revisão e configuração Release. Use o mesmo viewport (1280×720/100% DPI), fixtures offline sem extensões, e não use perfis reais. Meça: (a) 10 aberturas após reboot com fundo estável e 20 quentes até pintura visível e primeira ação aceita; (b) 120 s de repouso após 30 s de estabilização para 1, 10, 20 e 30 abas, cinco rodadas, memória privada e CPU da árvore de processos por CPU lógica detectada; (c) 60 trocas de abas por rodada e latência até a pintura, com título/fixture corretos e medição da memória após fechar; (d) pelo menos 300 pinturas visíveis por rodada, intervalo de pintura por GDI, sem chamar isso de FPS. Guarde contagens, mediana, dispersão e p95 apenas com amostra adequada; inclua travamentos e rodadas lentas em vez de descartá-los. Comparar navegadores só com funcionalidade equivalente. **Ainda não executado no hardware de referência; nenhum ganho alegado.**


## 32. Checkout da revisão e conferência dos caminhos

Foi concluído em Linux o checkout Git raso do **repositório principal** na revisão `2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8`. O HEAD e a raiz `5fc526ef1d8366e43bc9fbb01c685d43e8a1b2e6` conferiram. `git diff --quiet HEAD --` confirmou que os arquivos rastreados correspondem à revisão. `git ls-files -z` listou **526.443 entradas**: 526.180 arquivos rastreados e 263 gitlinks. O checkout mais os objetos Git ocupou 7,3 GiB naquele ambiente. A tentativa parcial da seção 31 permanece documentada como etapa anterior.

Conferimos **75 de 75 caminhos** dos 50 componentes na árvore integral. Em C41, as entradas concretas são `content/browser/attribution_reporting` e `components/privacy_sandbox`; em C44, `third_party` e `DEPS` delimitam a entrada para a investigação. Em quatro casos, o caminho é um gitlink, não fonte materializada no checkout: `v8`, `third_party/skia`, `third_party/webrtc` e `third_party/pdfium`, cada qual na revisão da seção 9.1. Existência e tipo do caminho não demonstram dependências efetivas em Windows.

**Próximo gate da Lista 1:** resolver dependências declaradas para alvos e configurações Windows de referência, incluindo DEPS externos antes de derivar build/runtime/teste. A captura visual física, a auditoria integral e os benchmarks também continuam abertos. Não foi iniciada outra lista.

## 33. Contratos por arquivo, checagem de avisos e prova Windows

A inspeção usa o checkout Chromium fixado da seção 32; os símbolos de teste foram conferidos com `git grep -n` no SHA, não executados. A tabela registra comportamento a comprovar, sem equiparar fixtures a paridade.

| Contrato | Evidência do Chromium e próximo critério no Nimbo |
|---|---|
| Fechar aba ativa num grupo | [`TestDetachTabInGroupNewSelection`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/tabs/tab_strip_model_unittest.cc#L1076). Ao fechar a ativa, confira próxima seleção e histórico das sobreviventes. Abas agrupadas ainda não demonstradas. |
| Seleção de aba na árvore acessível | [`AccessibilityEvents`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/views/tabs/tab_strip_unittest.cc#L261). Com duas abas sintéticas, validar nome, seleção única e notificação do controle. Não há prova física de leitor de tela. |
| Seleção de texto da barra de endereços | [`AccessibleTextSelectBoundTest`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/views/omnibox/omnibox_view_views_unittest.cc#L832). Verificar limites de seleção acessível, não só o texto visível. A entrada local limitada não comprova seleção de texto acessível. |
| URL acessível ao trocar de aba | [`UpdateAccessibleURLOnTabSelection`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/views/frame/browser_view_browsertest.cc#L1250). Conferir se a propriedade acessível acompanha a aba ativa. O smoke confirma o endereço do controle, não essa propriedade. |
| Ciclo de mídia | [`StartThenStopImmediately` e `DemuxerErrorDuringStop`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/media/base/pipeline_impl_unittest.cc#L449-L514). Testar parada precoce e falha durante parada antes de expor reprodução real. |
| Margens e área de impressão | [`SetPrinterPrintableArea`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/printing/print_settings_unittest.cc#L73). Validar unidade, tamanho da área e margens sem assumir spooler ou prévia. |
| Atualização e vida útil acessível no Windows | [`TreeObserverIsCalled`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/ax_tree_unittest.cc#L1074) e [`IAccessibleDetachedObject`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/platform/ax_platform_node_win_unittest.cc#L547). Notificar mudanças e não manter controle acessível após remover o objeto; sem prova de leitor de tela. |

**Grafo Windows.** A configuração alvo declara Windows/x64 conforme [BUILDCONFIG.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/config/BUILDCONFIG.gn#L24-L69). Depois de preparar e revisar DEPS, ferramenta e scripts numa instalação autorizada, registrar argumentos GN e usar `gn ls` para confirmar alvos; exportar `gn desc out/Lista1 //chrome:chrome deps --all --tree` e `gn desc out/Lista1 //chrome:chrome runtime_deps` separadamente. Gerar o grafo pode executar [detectores do toolchain Windows](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/config/win/visual_studio_version.gni#L27-L43); não se executaram hooks nem detectores nesta rodada. Lista de runtime não é lista de arquivos realmente instalados.

**Avisos do laboratório.** O verificador agora exige que caminho `license-file` declarado corresponda a um arquivo regular dentro do pacote. A busca por convenção não trata `LICENSED-FEATURES.txt` ou `LICENSE_CHECK.rs` como avisos. Novas regressões falharam na versão anterior; os seis testes da ferramenta passaram depois. A nova execução confirmou os mesmos 135 arquivos e os mesmos dez sem nome de aviso reconhecido. Continua sendo triagem, não conclusão de conformidade.

**Próxima prova visível.** `--smoke` termina antes de `ShowWindow`: os controles Win32 são reais, mas não é captura de janela normal. No Windows de referência, rodar Release sem a opção, abrir as páginas sintéticas Documents/About e verificar janela, foco, pixels e troca de aba. Para latência inicial viável no binário atual, medir lançamento até janela visível responder com o endereço `nimbo://newtab`; isso não é tempo de primeiro quadro. Medir comandos até o endereço responder também não é teclado até o quadro. O protocolo de repouso/RAM e comparação de funcionalidades continua na seção 31; não houve medição física nesta rodada.


## 34. Limites do checkout, da auditoria e do pacote Windows

**Inventário estático reproduzido.** Na mesma revisão da seção 32, os 263 caminhos modo Git `160000` de `git ls-tree -rz HEAD` coincidem exatamente com os 263 valores `submodule.*.path` de `git config --file .gitmodules --get-regexp`; todos têm entrada em `deps` no DEPS. O dicionário de nível superior tem 423 caminhos únicos prefixados por `src/`: 263 links Git e 160 declarações de artefatos sem gitlink (129 CIPD, 31 GCS). Para reproduzir, ler `deps` com `ast.parse` (sem avaliar expressões), comparar chaves após remover o prefixo e contar o `dep_type` literal entre as entradas sem gitlink. Exemplos Windows: [WebView2, WTL](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS#L1712-L1733) e [Screen AI amd64](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS#L3985-L3995). Nenhuma condição foi executada; não se contou o resultado de `recursedeps`, hooks ou distribuição. Os 160 não são 160 requisitos do navegador Windows.

**Grafo e pacote são provas diferentes.** No Windows, [`//chrome:chrome`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/BUILD.gn#L134-L168) é grupo: inclui o executável inicial, recursos e ação que produz o executável final. [`chrome_dll`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/BUILD.gn#L441-L459), [`setup`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/installer/setup/BUILD.gn#L12-L30) e [arquivo do instalador](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/installer/mini_installer/BUILD.gn#L146-L201) têm contratos distintos. Capturar separadamente o grafo efetivo do navegador, setup e mini-installer, suas dependências de execução e o inventário instalado. [`gin`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/gin/BUILD.gn#L102-L124) distingue V8 do arquivo de inicialização opcional; [`ui/gl`](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/gl/BUILD.gn#L64-L85) distingue stubs de bibliotecas reais. O pin não prova execução nem obrigações do pacote final.

**Contratos de download, localizados mas não executados.** O [contrato do item](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/download/public/common/download_item.h#L195-L207) separa pausa, retomada e cancelamento. Aceite futuro do Nimbo com dados sintéticos: retomar somente a representação validada e conferir bytes finais ([prova upstream](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/download/download_browsertest.cc#L2109)); cancelamento durante a retomada não pode reaparecer quando chega a resposta atrasada ([prova upstream](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/download/download_browsertest.cc#L3048)). Não houve implementação do fluxo nem navegação externa.

**Arquivo publicado não é distribuição.** O verificador do laboratório agora exige que nome e versão declarados no manifesto coincidam com o Cargo.lock mesmo se o checksum coincidir. Os dois controles negativos, um por campo incorreto, falharam antes da mudança; os 7 testes passaram depois. Os mesmos 135 arquivos publicados passaram pelo novo critério, 10 sem aviso reconhecido pela regra de nomes. Continuam pendentes revisão dos avisos e inventário instalado, sem afirmação de conformidade.

**Windows de referência.** Antes de cronometrar, validar identidade do CPU/GPU, adaptador ativo e driver, capacidade física de RAM, tipo do disco em que está o executável e modo/escala do monitor. DPI 96 de um processo que não reconhece a escala de DPI não prova que a tela usa escala 100%. No Release aprovado, sem `--smoke` e offline, testar foco e troca de abas sintéticas Documents/About em 1280×720 e redimensionamento em 800×600. Janela respondendo a mensagem não é apresentação do primeiro quadro. Capturas e métricas físicas ainda não obtidas; lista permanece em 9/15.


## 35. Evidência sem ambiguidade e próximos testes visíveis

**Arquivos publicados.** A triagem exige exatamente um `Cargo.toml` regular no caminho esperado do pacote. O checksum e a identidade continuam obrigatórios. Os três controles sintéticos (ausente, diretório, duplicado) não atendiam o critério antes; depois, passaram 8 testes, e os 135 arquivos do lock continuaram passando. Isso não valida o pacote instalado nem fecha a auditoria de licenças.

**Separação por alvo.** O [updater Windows](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/updater/BUILD.gn#L380-L414) declara `webview2_static`; o [wrapper WebView2](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/webview2/BUILD.gn#L5-L37) distingue o loader DLL em `data_deps` do alvo estático. WTL declara configuração de includes. Encontrar essas declarações não prova que o navegador principal instale ou carregue essas dependências.

**Destino de download.** A seleção de destino upstream distingue [confirmação, cancelamento e continuação sem confirmar](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/download/download_target_determiner.cc#L828-L857). Aceites independentes de pausa/retomada: fixture offline grava os bytes exatos no diretório escolhido; cancelar não cria arquivo final ou item concluído; arquivo preexistente permanece intacto sem confirmação de substituição. São critérios do mapa, não testes executados nem uma função implementada.

**Janela normal.** Em sessão Windows interativa, o primeiro teste pode confirmar que o executável Release sem `--smoke` abre a janela própria e que os controles Documents/About respondem. Um runner sem desktop interativo fica inconclusivo. A prova em VM não substitui captura visível nem desempenho no hardware de referência. Lista 1 continua em 9/15.


## 36. Inventário do DEPS executável e restauração de sessão

`python tools/inventory_chromium_deps.py CAMINHO_DO_CHROMIUM --commit 2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8` reproduz a seção 34 lendo objetos Git da revisão exata. A saída registra caminho, linha, tipo e condição textual, sem avaliar condições nem executar o DEPS. Confere o HEAD, a correspondência entre gitlinks e `.gitmodules`, e rejeita caminhos ou tipos que não pode classificar. Duas execuções produziram o mesmo inventário: 263 gitlinks, 129 caminhos CIPD e 31 GCS. Hash incorreto foi recusado. Isso **não** é um grafo GN efetivo, uma instalação ou um benchmark. 11 testes Python passaram.

**Restauração de sessão (C50).** Os contratos de [ordem e aba ativa](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/sessions/session_restore_browsertest.cc#L2449-L2466) e [aba fechada que não volta](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/sessions/session_restore_browsertest.cc#L2488-L2501) foram localizados, não executados. Para testar no Nimbo depois, usar páginas offline e perfis sintéticos separados; reabrir o perfil A não pode importar abas de B. O protótipo não comprova restauração.

**Estado da Lista 1: 9/15.** O próximo item independente do Windows é fechar o mapa de responsabilidades e eventos por componente. O grafo efetivo por alvo, o inventário do que é instalado e a experiência no Windows de referência continuam sem prova. Nada foi promovido ou distribuído.


## 37. Responsabilidades por arquivo: cinco fluxos

Leitura estática do Chromium fixado em `2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8`. Os arquivos abaixo foram localizados e inspecionados; nenhum teste upstream foi executado. O mapa não é prova de paridade nem de dependência efetiva de build.

| Fluxo | Encadeamento de responsabilidades | Limite no Nimbo |
|---|---|---|
| Favoritos (C21) | [BookmarkModel](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/bookmarks/browser/bookmark_model.h) mantém a árvore; [observer](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/bookmarks/browser/bookmark_model_observer.h) notifica mudanças; [storage](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/bookmarks/browser/bookmark_storage.cc) agenda a escrita e [codec](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/bookmarks/browser/bookmark_codec.cc) serializa; [loader](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/bookmarks/browser/model_loader.cc) carrega de modo assíncrono. | Modelo plano e limitado à sessão. A prova em CI não cobre reinício, árvore, isolamento de perfis ou importação. |
| Barra (C47) | [Views](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/views/omnibox/omnibox_view_views.cc) projeta edição e seleção; [EditModel](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/omnibox/omnibox_edit_model.cc) separa os eventos de edição de `AcceptInput` e `OpenMatch`; [AutocompleteInput](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/omnibox/browser/autocomplete_input.cc) classifica texto; [Controller](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/omnibox/omnibox_controller.cc) coordena sugestões. | Envio explícito de três destinos; sem classificação geral, sugestões, prova de seleção acessível ou sites externos. |
| Reabrir aba (C01/C22) | [TabStripModel](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/tabs/tab_strip_model.cc) solicita registro histórico ao fechar; [factory](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/sessions/tab_restore_service_factory.cc) seleciona serviço por perfil; [serviço](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/sessions/core/tab_restore_service_impl.cc) coordena registro/restauração; [comando do navegador](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/browser_commands.cc) pede `RestoreMostRecentEntry`. | Uma aba fechada em memória; não restaura após reinício. |
| Acessibilidade | [cache Blink](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/modules/accessibility/ax_object_cache_impl.h) prepara atualizações; [serializer](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/ax_tree_serializer.h) produz mudanças; [frame host](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/renderer_host/render_frame_host_impl.h) recebe eventos; [manager](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/platform/browser_accessibility_manager.h) aplica atualizações; [adaptador Windows](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/platform/ax_platform_node_win.h) projeta os dados para APIs acessíveis. | Controles nativos não demonstram árvore semântica da página ou leitor de tela. |
| Downloads (C23) | [manager](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/download/download_manager_impl.h) inicia e coordena; [item/observer](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/download/public/common/download_item.h) expõe estado e eventos; [item concreto](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/download/internal/common/download_item_impl.cc) implementa retomada e atualização; [arquivo](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/download/public/common/download_file.h) separa gravação/renomeio; [destino](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/download/download_target_determiner.h) escolhe caminho e classifica risco. | Não há gerenciador de downloads no Nimbo. |

**Prova distinta do produto:** no [CI Rust da revisão `d3eb562`](https://github.com/eron233/Nimbo/actions/runs/50732114552), Linux e Windows passaram; o smoke de janela oculta exercitou a faixa de favoritos do Nimbo. Não comprova aparência, foco real, teclado físico ou hardware de referência. A [checagem AppContainer](https://github.com/eron233/Nimbo/actions/runs/50732114577) do JS nesse mesmo SHA falhou no Windows, mantendo bloqueada a navegação externa. A Lista 1 segue 9/15; o mapa dos 50 componentes ainda não terminou.


## 38. Pré-revisão do build Windows x64

Alvo inicial: `//chrome:chrome`, `target_os="win"`, `target_cpu="x64"`. Chromium fixado em `2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8`. Esse é o recorte da revisão, não um ambiente configurado. Reexecute `python tools/inventory_gn_scripts.py CAMINHO_DO_CHROMIUM` para localizar os pontos abaixo. O inventário repetiu byte a byte e não executou scripts.

| Ocorrência | Condição, entrada e efeito observado na fonte |
|---|---|
| [visual_studio_version.gni:29](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/config/win/visual_studio_version.gni#L27-L37) | `get_toolchain_dir` quando o caminho de VS não foi fornecido; resolve VS/SDK/WDK e runtimes. |
| [win/BUILD.gn:24](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/toolchain/win/BUILD.gn#L17-L32) | `copy_dlls` no toolchain padrão; usa diretório de build, modo Debug/Release e CPU. Pode gravar DLLs de runtime e do depurador na saída. |
| [win/BUILD.gn:64](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/toolchain/win/BUILD.gn#L55-L76) | Chamada exclusiva de UWP (`winuwp`), produz `environment.store_*`; fora do desktop x64 definido aqui. |
| [win_toolchain_data.gni:9/21/33](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/toolchain/win/win_toolchain_data.gni#L5-L40) | Defaults desktop x86 e x64, com ARM64 condicionado à CPU de alvo ou de host. Recebem VS, SDK e runtimes, e podem gerar `environment.x86/x64/arm64`. Defaults declarados não significam chamadas alcançadas. |

**Objetos conferidos.** [vs_toolchain.py](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/vs_toolchain.py) (`23b5ced76fcb1b6b64f4c9080110abff3f0a68b0`) distingue VS instalado de toolchain gerenciado; em modo gerenciado uma descoberta pode atualizar `win_toolchain.json` ou invocar o helper do depot_tools mesmo com opção sem download. [setup_toolchain.py](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/toolchain/win/setup_toolchain.py) (`34be00a458a4d52808c6df3b6267c530ec82183c`) lê dados do SDK e pode chamar SetEnv ou vcvarsall, gera bloco de ambiente e procura compilador/includes. Não publicar os blocos brutos: podem carregar caminhos do perfil e variáveis do ambiente. [DEPS](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS#L4304-L4339) (`6d0672d2c2aa5d6eff02d271168ac4e0bc7d74fa`) declara separadamente o hook `win_toolchain` com atualização forçada; Clang de revisão HEAD é condicional, diferente do pacote pré-compilado declarado no DEPS. Esta revisão cobre as seis chamadas diretas selecionadas, não o fechamento transitivo.

**Aceite ainda pendente.** Antes de gerar, registrar as revisões exatas do GN/depot_tools/compilador/SDK e os argumentos, revisar os imports, hooks e ações transitivas necessários e materializar dependências num ambiente descartável sem credenciais pessoais. Depois, guardar o grafo de build e as dependências de execução em saídas separadas, com rótulo de toolchain, e verificar a repetição limpa. Nenhuma dessas etapas de execução foi feita. A Lista 1 permanece em 9/15.

## 39. Responsabilidades por arquivo: sessão, perfil e serviços da aba

Leitura estática da revisão fixada `2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8`. Complementa os fluxos da seção 37; não comprova equivalência funcional do Nimbo.

| Fluxo | Fronteira verificada na fonte | Prova que ainda falta no Nimbo |
|---|---|---|
| Restaurar após reiniciar | [Restauração](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/sessions/session_restore.cc#L379-L386) pede a sessão anterior ao serviço obtido pela [fábrica por perfil](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/sessions/session_service_factory.cc#L26-L35); [serviço base](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/sessions/session_service_base.cc#L648-L668) reconstrói a sessão a partir dos comandos armazenados. | Reiniciar o processo com dois perfis sintéticos e comprovar que cada um restaura apenas suas próprias abas. Reabrir uma aba fechada em memória não é essa prova. |
| Criar perfil | [Gerenciador](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/profiles/profile_manager.cc#L850-L883) registra o objeto criado pelo [auxiliar assíncrono](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/profiles/profile_manager.cc#L1333-L1336), que chama [Profile::CreateProfile](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/profiles/profile_impl.cc#L363-L392). O gerenciador grava [metadados separadamente](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/profiles/profile_manager.cc#L1065-L1082). | Criar e selecionar dois perfis locais sem cruzar favoritos ou histórico. |
| Permissões da aba | [Contexto de permissão](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/permissions/permission_context_base.cc#L653-L682) cria e entrega a solicitação ao gerenciador do WebContents. [Gerenciador](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/permissions/permission_request_manager.cc#L223-L246) recebe a solicitação; a [fábrica de prompt](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/permissions/permission_request_manager.cc#L1175-L1183) é configurada separadamente. | Validar concessão, recusa e cancelamento em laboratório sintético após existir uma integração de páginas isolada. |
| Tradução e ortografia | [Cliente de tradução](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/translate/chrome_translate_client.cc#L254-L274) liga o driver da aba ao [gerenciador de tradução](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/translate/core/browser/translate_manager.cc#L133-L156). Separadamente, a [fábrica ortográfica](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/spellchecker/spellcheck_factory.cc#L31-L54) cria o serviço por contexto; o [serviço](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/spellchecker/spellcheck_service.cc#L169-L192) observa preferências de idioma/dicionário. | Usar texto sintético para provar a separação entre idioma da aba, preferências do perfil e correção ortográfica. |
| Notificação de mídia | [Observador de mídia](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/media/media_web_contents_observer.cc#L112-L131) leva início e término da reprodução a WebContentsImpl. | Com mídia local sintética, comprovar atualização do estado por aba; não é prova de reprodução ou aceleração gráfica no Nimbo. |
| Preferências | [WebUI](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/webui/settings/settings_ui.cc#L420-L423) monta recursos da página. No caminho separado SettingsPrivate, o [delegado](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/extensions/api/settings_private/settings_private_delegate.cc#L27-L63) encaminha consultas e mudanças a PrefsUtil por perfil. [PrefsUtil](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/extensions/api/settings_private/prefs_util.cc#L1295-L1315) checa a lista de chaves e distingue preferências geradas do serviço de preferências. | Distinguir preferência por perfil de configuração global e provar persistência após reinício. |

Evidência do laboratório, separada do inventário: a [revisão `c5b713c`](https://github.com/eron233/Nimbo/actions/runs/50756431134) passou no CI Rust (Linux e Windows), incluindo o teste dos controles nativos no Windows. O [CI JS da mesma revisão](https://github.com/eron233/Nimbo/actions/runs/50756431090) passou no Linux, mas falhou na checagem de restrições do AppContainer no Windows. Navegação externa continua desabilitada. Esta revisão do mapa não encerra nenhum dos seis critérios restantes da Lista 1 (9/15).

## 40. Alvo Chrome Windows: do código declarado à prova de build

Evidência estática do Chromium fixado, não um grafo resolvido:

- [//chrome:chrome](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/BUILD.gn#L134-L159) aponta para `:chrome_initial`, `:packed_resources` e, em Windows, `:reorder_imports`. A [ação Windows](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/BUILD.gn#L84-L106) usa `initialexe/chrome.exe` e seu PDB como entradas e declara o executável e PDB finais. O [executável inicial](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/BUILD.gn#L195-L226) referencia DLL, manifesto e `chrome_elf`. Auditar o rótulo GN explícito, não inferir equivalência pelo nome do binário.
- [Módulos de instalação](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/install_static/BUILD.gn#L18-L88): primário e secundário dependem do utilitário estático, que depende da geração de versão e expõe `nt_registry`. A marca escolhida altera a seleção de fontes. O [mini-instalador](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/installer/mini_installer/BUILD.gn#L114-L201) consome manifestos de execução distintos e artefatos do navegador e do setup. A dependência vai do instalador para esses alvos, não o inverso.
- O DEPS fixa [GN](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS#L584-L585) em `3592282f644d1cad80a621d2789de2b6cf6ce16a` e escolhe [o pacote Windows pelo host](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS#L1226-L1235), não pelo alvo. A [cópia de depot_tools no checkout](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS#L2284-L2285) é `9c3cbc719d934c8f248ad21103c06abf6997404f`; o [hook sobre essa cópia](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS#L4245-L4254) não fixa uma instalação arbitrária no PATH. A cópia de auditoria não contém o GN Windows, clang-cl ou gclient nesses caminhos esperados.

**Pacote de evidência, quando houver ambiente Windows descartável e dependências revisadas.** Guardar revisão e procedência das ferramentas, versões reais do VS/SDK, modo local/gerenciado e configuração GN efetiva, incluindo arquitetura, toolchains de host/alvo, marca, debug, componente compartilhado e build oficial. As [regras de build](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/config/BUILDCONFIG.gn#L49-L63) herdam alvo do host se omitido, e a [seleção Windows](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/config/BUILDCONFIG.gn#L280-L293) distingue desktop/UWP. A [instrução de build fixada](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/docs/windows_build_instructions.md#L24-L59) não certifica as ferramentas de nenhum PC do projeto.

Após geração revisada, guardar separadamente: (1) inventário de rótulos com `gn desc out/NimboWinAudit //chrome:chrome deps --all`, mais arestas diretas verificáveis com `deps --all --tree`; (2) caminhos relativos de execução com `gn desc out/NimboWinAudit //chrome:chrome runtime_deps`; (3) se houver build, inventário de arquivos realmente produzidos e licenças aplicáveis. O [manual do GN na revisão fixada](https://gn.googlesource.com/gn/+/3592282f644d1cad80a621d2789de2b6cf6ce16a/docs/reference.md) distingue as duas primeiras saídas. Compare uma segunda geração limpa sob os mesmos argumentos. Nenhuma geração, instalação ou execução de hook foi feita. A Lista 1 segue 9/15.

## 41. Índice Windows por arquivo: APIs, eventos e responsabilidades

Este índice liga IDs da Lista 1 a um ponto de código e a uma prova observável. Complementa as seções 33, 37 e 39, sem alterar retroativamente a matriz histórica da seção 30. C22 cobre sessão; C50 é diagnóstico de falha. Referências são estáticas, na revisão fixada do Chromium e nos respectivos pins para V8 e Skia. A coluna de verificação descreve **testes ainda necessários**; não demonstra implementação, Windows físico, paridade ou liberação de navegação.

| ID | Ponto de entrada, evento ou responsabilidade | Verificação alvo no Nimbo |
|---|---|---|
| C01 | [entrada Win32](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/app/chrome_exe_main_win.cc#L375-L385) → [loader da DLL](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/app/main_dll_loader_win.cc#L366-L379) resolve e chama o ponto de entrada. | Distinguir criação de processo, janela e primeiro quadro. |
| C04 | [desktop_window_tree_host_win.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/views/widget/desktop_aura/desktop_window_tree_host_win.cc#L447-L479) cria e inicializa o manipulador da janela nativa. | Validar foco, teclado e redimensionamento sob janela real. |
| C05 | [html_document_parser.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/core/html/parser/html_document_parser.cc#L1043-L1066) encaminha tokens para construção da árvore. | Comparar DOM sintético normal e malformado. |
| C06 | [harfbuzz_shaper.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/platform/fonts/shaping/harfbuzz_shaper.cc#L1136-L1175) transforma texto em resultado de shaping. | Verificar glifos complexos, medida e fallback; bitmap não cobre isso. |
| C07 | [v8_script_runner.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/bindings/core/v8/v8_script_runner.cc#L164-L189) compila no contexto do estado do script. | Verificar contexto, exceções e ordem das microtarefas; não decidir motor por microbenchmark. |
| C08 | [entrada JS do Wasm](https://github.com/v8/v8/blob/8834c1c4e0b15b18f98500535af3a4026023b206/src/wasm/wasm-js.cc#L1286-L1322) encaminha a instanciação de módulo. | Testar módulo local mínimo e rejeição de entrada inválida. |
| C09 | [compositor.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/compositor/compositor.cc#L356-L364) entrega o frame sink ao host. | Separar composição e transporte; medir GPU e software em máquinas identificadas. |
| C10 | [SkCanvas::drawRect](https://github.com/google/skia/blob/24511a380566c5f3825552f27a84723102814803/src/core/SkCanvas.cpp#L1799-L1808) encaminha o retângulo para desenho. | Comparar pixels de cenas fixas e custo, não apenas a presença de janela. |
| C15 | [storage_partition_impl.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/storage_partition_impl.cc#L1828-L1856) expõe armazenamento local e cotas por partição. | Dois contextos sintéticos com a mesma chave não devem compartilhar o valor. |
| C16 | [permission_manager.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/permissions/permission_manager.cc#L463-L475) delega a revogação ao contexto que trata a permissão. | Revogar uma permissão sintética sem afetar outro contexto. |
| C17 | [host_content_settings_map.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/content_settings/core/browser/host_content_settings_map.cc#L972-L981) notifica a mudança com os padrões de escopo. | Alterar apenas o par de padrões de teste e manter um par de controle. |
| C18 | [adicionado](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/profiles/profile_attributes_storage.cc#L465-L469) e [removido](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/profiles/profile_attributes_storage.cc#L522-L525) notificam o ciclo de metadados. | Criar/remover um perfil sintético preservando o outro. |
| C19 | [pref_value_store.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/prefs/pref_value_store.cc#L146-L154) encaminha ao observador mudanças efetivas de preferência. | Verificar mudança efetiva separada de gravação que não muda o valor aplicado. |
| C20 | [browsing_history_handler.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/webui/history/browsing_history_handler.cc#L1114-L1120) notifica exclusão do histórico da página interna. | A limpeza de Voltar/Avançar da aba do Nimbo não substitui busca ou exclusão do histórico persistido por perfil. |
| C22 | [session_service.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/sessions/session_service.cc#L393-L417) registra fechamento ou adia o de última janela. | Separar reabrir aba durante a sessão de restaurar o estado após reinício. |
| C23 | [download_bubble_update_service.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/download/bubble/download_bubble_update_service.cc#L836-L873) reflete eventos da fila no cache e na janela do perfil. | Propagar progresso e encerramento só à janela do perfil correto. |
| C25 | [content_autofill_driver.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/autofill/content/browser/content_autofill_driver.cc#L695-L706) encaminha eventos de formulário ao gerenciador. | Detecção de formulário não comprova preenchimento; usar campos fictícios. |
| C28 | [extension_registry.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/extensions/browser/extension_registry.cc#L67-L87) emite eventos de carga, prontidão e descarga. | Validar ordem do ciclo com extensão sintética antes de qualquer uso externo. |
| C29 | [chrome_web_ui_controller_factory.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/webui/chrome_web_ui_controller_factory.cc#L252-L261) resolve o controlador de página interna ou não fornece um. | URL interna desconhecida não deve resolver por engano. |
| C32 | [pdfium_engine.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/pdf/pdfium/pdfium_engine.cc#L1450-L1470) cria o carregador e pede os dados iniciais do documento. | Abrir PDF sintético, comparar primeira página e rejeitar erro sem travar. |
| C33 | [print_settings.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/printing/print_settings.cc#L425-L447) registra área de impressão e margens relacionadas. | Testar geometria e orientação independentemente do spooler. |
| C34 | [hwnd_message_handler.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/views/win/hwnd_message_handler.cc#L2440-L2452) delimita pedidos da janela; [provedor UIA](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/ui/accessibility/platform/ax_platform_node_win.cc#L5258-L5276) atende padrões. | Testar nome, papel, seleção e foco pelo leitor de tela; smoke nativo não basta. |
| C35 | [devtools_window.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/devtools/devtools_window.cc#L1030-L1044) delega inspeção e abre o painel de elementos. | Fixture local: selecionar nó e verificar o painel correspondente, sem expor depuração remota. |
| C36 | [page_node_impl.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/performance_manager/graph/page_node_impl.cc#L646-L650) atualiza e notifica estado de ciclo de vida. | Provar economia versus custo de retomada; mudança de estado não prova economia. |
| C46 | [device_service.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/services/device/device_service.cc#L316-L326) liga o provedor de sensores; não concede permissão. | Separar ligação de serviço e autorização por contexto sintético. |
| C48 | [policy_service_impl.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/policy/core/common/policy_service_impl.cc#L332-L359) combina políticas e notifica anterior/atual por namespace. | Aplicar alteração fictícia sem cruzar domínios. |
| C50 | [crashpad_win.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/crash/core/app/crashpad_win.cc#L165-L179) inicializa o handler de diagnóstico Windows. | Separar falha, recuperação de sessão e envio; Nimbo prevê diagnóstico local. |

**Grafo ainda bloqueado.** A [pré-checagem no runner Windows x64](https://github.com/eron233/Nimbo/actions/runs/50776378248/job/156691451705) encontrou VS com ferramentas x86/x64 versão `18.13.12503.80` e apenas o SDK `10.0.26100.0` com layout x64 completo. Não havia candidato completo 28000, exigido pela revisão do Chromium (pacote `10.0.28000.2270`). GN, Clang fixado, procedência e ferramentas de depuração também não foram verificados nessa execução. A próxima execução do grafo exige um ambiente descartável autorizado com o SDK e as dependências fixadas, após revisar os scripts. Não se executaram instalações, hooks ou GN. O mapa avança, mas os critérios do §8 não mudam nesta revisão.

## 42. Fechamento do índice estático por arquivo (C01–C50)

Esta seção completa, com os 23 IDs restantes, os 27 IDs da seção 41. Para cada linha há um arquivo da revisão fixada, um contrato/responsabilidade observável e um limite ou teste futuro do Nimbo. Os IDs foram conferidos contra a sequência C01–C50, sem repetição nem lacuna. Isto fecha **apenas** o critério do mapa de arquivos no §8, não a resolução de dependências efetivas nem uma auditoria exaustiva de todos os arquivos dos componentes.

| ID | Ponto de entrada, evento ou responsabilidade | Verificação alvo no Nimbo |
|---|---|---|
| C02 | [navigation_request.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/renderer_host/navigation_request.cc#L7526-L7550): Confirma resposta processada antes de atualizar os parâmetros de histórico do commit. | Página não confirmada não muda histórico do documento ativo. |
| C03 | [render_process_host_impl.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/browser/renderer_host/render_process_host_impl.cc#L4464-L4477): Notifica RenderProcessReady depois de canal e processo estarem prontos. | Supervisor do laboratório ainda não é processo renderizador. |
| C11 | [url_loader.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/services/network/url_loader.cc#L2145-L2152): Emite estado final ao cliente e encerra o carregador. | Testar respostas locais, cancelamento e erro sem navegação pública. |
| C12 | [gurl.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/url/gurl.cc#L178-L192): Resolve endereço relativo contra base válida e devolve URL vazia em falha. | Barra com três destinos internos não comprova parser web. |
| C13 | [connector.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/mojo/public/cpp/bindings/lib/connector.cc#L376-L390): Despacha leituras disponíveis e distingue encerramento do par de outros erros. | Provar encerramento do canal e resposta no protocolo local. |
| C14 | [content_main_runner_impl.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/content/app/content_main_runner_impl.cc#L1133-L1138): Inicializa o sandbox no arranque do processo Windows e falha a inicialização se não obtiver sucesso. | Manter bloqueio de conteúdo externo até validar as restrições do Nimbo. |
| C21 | [bookmark_bar_view.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/views/bookmarks/bookmark_bar_view.cc#L1583-L1591): Assina as mudanças do serviço de favoritos por perfil. | Favoritos internos em memória não comprovam persistência nem importação. |
| C24 | [manage_passwords_ui_controller.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/ui/passwords/manage_passwords_ui_controller.cc#L1212-L1218): Encaminha a UI de configurações para o contexto da aba; não descreve dados do cofre. | Sem cofre comprovado; usar dados fictícios e consentimento explícito na migração. |
| C26 | [external_process_importer_host.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/importer/external_process_importer_host.cc#L93-L111): Prepara cliente de processo e ponte antes de iniciar importação. | Provar migração consentida e por perfil com dados fictícios. |
| C27 | [sync_service_impl.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/sync/service/sync_service_impl.cc#L574-L585): Agenda inicialização do motor de sincronização quando o serviço está pronto. | Nimbo não sincroniza perfis; qualquer serviço futuro é opcional. |
| C30 | [service.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/services/audio/service.cc#L145-L160): Instancia sob demanda e liga a fábrica de streams ao gerenciador de áudio. | Medir abrir, parar e liberar stream local sem manter trabalho ocioso. |
| C31 | [rtc_peer_connection.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/renderer/modules/peerconnection/rtc_peer_connection.cc#L850-L874): Cria e inicializa handler de conexão; mapeia integração Blink, não toda a WebRTC. | Chamadas autorizadas locais, sem depender de sites. |
| C37 | [database_manager.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/safe_browsing/core/browser/db/database_manager.h#L97-L110): Entrega vereditos a callbacks de navegação e download. | Testar ligação de veredito sintético ao fluxo correspondente, sem abrir sites. |
| C38 | [update_service.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/updater/update_service.h#L121-L140): Distingue progresso de atualização do callback final. | Provar ordem de estados em ensaio local; não autoriza distribuição. |
| C39 | [metrics_service.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/metrics/metrics_service.cc#L1395-L1408): Separa envio agendado do registro de métricas. | Excluir telemetria comportamental; diagnóstico local não envia dados. |
| C40 | [ukm_recorder_impl.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/ukm/ukm_recorder_impl.cc#L819-L832): Associa URL a uma fonte de métrica. | Excluir correlação de URL com métricas de uso. |
| C41 | [privacy_sandbox_service.h](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/privacy_sandbox/privacy_sandbox_service.h#L10-L18): Define a fronteira de configurações da UI que alimenta APIs de privacidade e publicidade por preferências. | Não implementar perfilamento/atribuição publicitária; isso não comprova o bloqueador de anúncios. |
| C42 | [identity_manager_factory.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/chrome/browser/signin/identity_manager_factory.cc#L85-L96): Distingue criação preguiçosa de consulta sem criação, por perfil. | Perfis locais sem conta obrigatória; login de sites é outro contrato. |
| C43 | [BUILDCONFIG.gn](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/build/config/BUILDCONFIG.gn#L280-L314): Seleciona toolchain Windows ou UWP e aceita a sobrescrita explícita. | Registrar a configuração efetiva do alvo Windows x64 no grafo separado. |
| C44 | [DEPS](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/DEPS#L1226-L1235): Condiciona o pacote de GN à plataforma do host e ao pin. | Conferir procedência; declarar pacote não significa materializá-lo. |
| C45 | [run_web_tests.py](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/third_party/blink/tools/blinkpy/web_tests/run_web_tests.py#L237-L249): Encaminha execução ao gerenciador e retorna código de saída. | Separar fixtures do produto de uma execução real de conformidade no Windows. |
| C47 | [autocomplete_controller.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/omnibox/browser/autocomplete_controller.cc#L2469-L2493): Publica resultado atualizado e notifica observadores. | Testar sugestões locais e cancelamento antes de integrar busca. |
| C49 | [content_translate_driver.cc](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/components/translate/content/browser/content_translate_driver.cc#L279-L319): Despacha tradução aos frames da página e agrega retornos. | Ação explícita, fixture sintético e sem envio de texto pessoal. |

**Próximo critério.** O grafo efetivo precisa de um Windows descartável com a [versão exata do SDK](https://learn.microsoft.com/en-us/windows/apps/windows-sdk/downloads#windows-11--28000-versions), os bins fixados, os scripts/DEPS revisados e os [100 GB livres em NTFS](https://github.com/chromium/chromium/blob/2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8/docs/windows_build_instructions.md#L13-L20) indicados no guia. O runner padrão usado tem evidência de SDK 26100, não 28000, e sua [especificação pública](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#standard-github-hosted-runners-for-public-repositories) não garante espaço suficiente. Sem provisionar ou instalar nesta etapa. Os critérios de visual de referência, licenças transitivas, benchmarks de referência e reconciliação final também permanecem abertos. A Lista 2 não foi iniciada.

## 43. Evidência direta do laboratório Windows: binário e latência do CLI

**Dependências do executável, não da distribuição.** No [build Windows x64 da revisão `45561f3`](https://github.com/eron233/Nimbo/actions/runs/50783137359/job/156714357280), o Release MSVC/Rust 1.85.1 passou no teste de controles nativos. O Cargo resolveu somente o pacote local `nimbo-core 0.1.0`, sem crates externos nesse workspace. O `nimbo-desktop.exe` mediu 251.904 bytes, SHA-256 `195989a44d30469832cf25cfa968c1a243f38f1392084391f8883e1e284dd84a`. O relatório PE lista APIs UCRT, `COMCTL32`, `GDI32`, `KERNEL32`, `NTDLL`, `USER32` e `VCRUNTIME140`. São nomes importados; não são arquivos empacotados, composição transitiva em tempo de execução nem prova de avisos distribuídos. O manifesto Cargo não declara licença; existe texto Apache-2.0 na raiz, enquanto o README propõe dupla licença ainda sujeita a confirmação. Não tratar proposta como licença definitiva. Esta prova não inclui o laboratório Boa nem Chromium.

**Medição executada no Windows.** No [runner da revisão `c4f60c4`](https://github.com/eron233/Nimbo/actions/runs/50783910672/job/156717011673), Windows `10.0.26100.0`, imagem `20261213.340.1`, Python `3.12.10`, o teste executou `nimbo-lab.exe` Release em 99 processos sintéticos: 3 aquecimentos descartados e 30 resultados conferidos para cada caso. O hash do executável medido foi `d5abd3ae20164b9bc469e2a1b4e5831d7e1d0be3f942ac3e56e9031dbf48db39`.

| Abas internas | Comandos | Amostras válidas | Mediana (ms) | p95 (ms) |
|---:|---:|---:|---:|---:|
| 1 | 61 | 30 | 5,571 | 5,821 |
| 10 | 79 | 30 | 5,651 | 5,875 |
| 30 | 119 | 30 | 5,781 | 6,227 |

A medição inclui início do processo, comandos em memória e pipes. Não mede primeiro quadro, foco, RAM/CPU/GPU/energia ou uso na máquina de referência; não comparar como regressão com Linux ou outra VM. Nenhum novo critério do §8 é fechado por essas duas evidências; Lista 1 em 10/15.

## 44. Prova de arranque da janela Win32: Windows hospedado

Na [execução de `94bad1b`](https://github.com/eron233/Nimbo/actions/runs/50786014017/job/156724165556), a pré-condição de desktop interativo passou. O binário Release foi lançado normalmente cinco vezes, sem opção de teste oculto, e atingiu em cada tentativa uma janela com estilo visível, área cliente e resposta limitada no campo interno `nimbo://newtab`. O script confere classe, PID e identidade do desktop antes de operar somente a janela que criou; não há captura, teclado sintético, nem URL externa. As cinco instâncias foram encerradas pelo caminho de fechamento normal.

Tempos observados do início do processo até a resposta: **73,789 / 60,340 / 68,179 / 67,168 / 71,779 ms**; mediana **68,179 ms**. O intervalo de sondagem e a VM afetam a medida. Cinco observações não sustentam p95, comparação de desempenho, primeiro quadro ou resultado perceptual. A prova também não cobre janelas do Chromium de referência, foco, Narrador ou hardware de referência. Continua parcial nos critérios visual e de desempenho; a Lista 1 fica em 10/15.

## 45. Dependências do laboratório JavaScript no Windows x64

Na [execução Windows do commit `717e0df`](https://github.com/eron233/Nimbo/actions/runs/50786579197/job/156726076500), a etapa de auditoria concluiu com sucesso independentemente do teste de isolamento. A resolução do Cargo, filtrada para Windows x64 MSVC e calculada sem rede a partir do lockfile, identificou 133 pacotes (131 de registro). Para o lockfile completo, foram conferidos 135 arquivos de pacotes por checksum e declaração de licença. O inventário encontrou dez pacotes sem arquivo de aviso com nome reconhecido; essa indicação não prova ausência de licença e precisa de revisão de conteúdo e das obrigações de redistribuição.

Os testes offline de JavaScript passaram. A etapa de restrições do AppContainer falhou; nenhum acesso a sites externos foi liberado. Esse resultado se refere ao laboratório JavaScript, não às dependências do executável Win32 de §43, à distribuição final nem ao grafo do Chromium. O critério de auditoria completa continua aberto (Lista 1: 10/15).

## 46. CPU e memória da janela offline em Windows hospedado

Na [execução Windows do commit `f6ae1e8`](https://github.com/eron233/Nimbo/actions/runs/50796085335/job/156758192639), cinco lançamentos do `nimbo-desktop.exe` Release confirmaram a janela responsiva em `nimbo://newtab` e encerraram normalmente. Os contadores são do processo próprio. O intervalo começou depois de verificar a janela; não houve sondagem de controles durante a espera.

| Execução | CPU acumulada ao responder (ms) | Repouso observado (ms) | CPU no intervalo (ms) | Memória residente (bytes) | Memória privada (bytes) |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 46.875 | 1004.729 | 0 | 15130624 | 2674688 |
| 2 | 15.625 | 1001.591 | 0 | 15147008 | 2695168 |
| 3 | 31.25 | 1006.196 | 0 | 15151104 | 2686976 |
| 4 | 31.25 | 999.906 | 15.625 | 15151104 | 2678784 |
| 5 | 15.625 | 1000.223 | 0 | 15142912 | 2666496 |

Residente na amostra: aproximadamente 14,43–14,45 MiB; privado: 2,54–2,57 MiB. CPU zero significa nenhuma variação observada nessa resolução, não ausência garantida de trabalho. Testes Rust no mesmo job: 103 aprovados. Não cobre picos de RAM, mais abas, GPU, I/O, energia, motor JavaScript, hardware de referência nem comparação com Chrome. O critério de benchmark reproduzível na máquina-alvo permanece aberto; Lista 1: 10/15.

## 47. Origem dos avisos dos pacotes Boa

O lockfile de `experiments/js` da revisão `3fadef1` foi comparado integralmente com a cópia local. Nove arquivos de pacote no cache passaram na verificação de checksum desse lockfile; nenhum contém um arquivo de licença/aviso reconhecido. Cada manifesto declara `Unlicense OR MIT` e aponta ao repositório Boa. Os metadados de origem incluídos nos arquivos permitiram localizar as duas revisões de publicação:

| Pacotes do lockfile | Revisão upstream indicada pelo pacote | Arquivos verificados na árvore upstream |
| --- | --- | --- |
| `boa_ast`, `boa_engine`, `boa_gc`, `boa_interner`, `boa_macros`, `boa_parser`, `boa_string` 0.22.0 | [337a366](https://github.com/boa-dev/boa/tree/337a3668a0dc86dd401ea20906e782249a64a228) | `LICENSE-MIT`, `LICENSE-UNLICENSE` |
| `small_btree` e `tag_ptr` 0.1.0 | [ad8739f](https://github.com/boa-dev/boa/tree/ad8739f5e0b51d20faf7a2cce98afa5c40121438) | mesmos caminhos e blobs |

Blobs: `LICENSE-MIT` = `d87a9e81ddc8b3e77715796fa28b983c3f9ee4b1`; `LICENSE-UNLICENSE` = `cf1ab25da0349f84a3fdd40032f0ce99db813b8b`. Isso identifica fontes para a revisão de avisos, não uma escolha de licença nem aprovação de redistribuição. O décimo pacote apontado no §45, `r-efi 7.2.0`, não estava no cache consultado nesta rodada; o arquivo não foi verificado aqui. A auditoria completa continua aberta; Lista 1: 10/15.

**Complemento: `r-efi 7.2.0`.** A [página da versão publicada](https://docs.rs/crate/r-efi/7.2.0) declara `MIT OR Apache-2.0 OR LGPL-2.1-or-later` e aponta para `AUTHORS`. A [árvore upstream da versão, fixada em `c0371ab`](https://github.com/r-efi/r-efi/tree/c0371abfefa6e779867c378f62f750747e320ca9), contém [`AUTHORS`](https://github.com/r-efi/r-efi/blob/c0371abfefa6e779867c378f62f750747e320ca9/AUTHORS), que declara as três opções. O detector de nomes convencionais do §45 não procura por `AUTHORS`; portanto, o alerta não deve ser interpretado como falta de licença. A prova é da publicação e da fonte upstream, não de presença de `AUTHORS` dentro do arquivo de pacote nem de empacotamento no Windows. Todos os dez alertas agora têm uma fonte upstream candidata identificada. A auditoria da distribuição final continua aberta.

## 48. Página estática local: do HTTP aos pixels Win32

- [`cb0614d`, CI Windows x64](https://github.com/eron233/Nimbo/actions/runs/50820730441/job/156842315368): uma resposta HTML sintética, servida exclusivamente em loopback, passou pelo parser, DOM, layout e rasterizador. O teste conferiu texto e cores.
- [`51b165d`, CI Windows x64](https://github.com/eron233/Nimbo/actions/runs/50821589385/job/156845260757): `paints_loopback_page_with_window_presenter` e `renders_a_static_page_received_over_local_http` passaram. A mesma página chegou ao apresentador usado pela janela real; a transferência para um bitmap Win32 em memória confirmou fundo, cartão e tinta do texto. Não houve captura de tela ou janela visível nesse teste.
- O HTTP/1.0 é um transporte de fixture compilado somente em testes; não acrescenta cliente HTTP/HTTPS ao navegador. Não passa pela barra de endereços, não executa JavaScript e não aceita conteúdo externo. O caminho da janela normal está inalterado.
- No [CI JavaScript da mesma revisão](https://github.com/eron233/Nimbo/actions/runs/50821589263/job/156845261015), as fixtures offline passaram, mas a verificação AppContainer falhou. O bloqueio de navegação externa permanece. O próximo marco distinto é integrar a página à navegação de laboratório e confirmar, separadamente, o isolamento do processo que executaria scripts.

Prova parcial funcional; nenhum critério de §8 foi fechado nesta rodada. Lista 1: 10/15.

## 49. Página local pela barra na janela visível

A [prova Windows x64](https://github.com/eron233/Nimbo/actions/runs/50823360526/job/156851414830) abre a janela própria em modo opt-in, envia `nimbo://documents` ao controle de endereço e confirma o marcador `Nimbo HTTP local` no controle de conteúdo. Ao voltar para a página anterior, o marcador some. O teste usa comandos Win32 no próprio processo, não teclado físico. O ensaio falhou antes da implementação e passou depois.

Para testar manualmente num checkout Windows x64 com ambiente Rust já configurado: `cargo +1.85.1 run --locked --offline --release --bin nimbo-desktop -- --local-page-lab`. Na barra, abrir `nimbo://documents`. O modo normal não realiza a troca. A fixture parte de um servidor criado no próprio processo e preso ao loopback; só aceita a resposta sintética esperada. Não aceita endereço HTTP público nem executa scripts. A prova de pixels do §48 continua distinta da prova dos controles nesta janela.

Sites públicos só entram depois que o carregamento de documentos e a execução de conteúdo estiverem isolados, incluindo separação entre origens e verificação de limites do processo real. O modo local não fecha esse requisito nem altera o 10/15 da Lista 1.

### 49.1. Primeira prova do worker JavaScript em AppContainer

Na [execução Windows x64 de `b8d3009`](https://github.com/eron233/Nimbo/actions/runs/50823832232/job/156853046927), o mesmo binário do worker executou uma ação JavaScript fixa em um AppContainer temporário sem capacidades adicionais, após conferir o próprio token e instalar seus limites de recursos. Chamado fora de AppContainer, o modo reservado não concluiu. Essa etapa não usa scripts de páginas, não integra o worker ao processo gráfico e não prova isolamento entre origens.

A verificação independente de restrições negou leitura/escrita no arquivo sintético, mas a conexão TCP expirou; expiração não prova uma negativa de permissão. O job geral permanece vermelho e a navegação externa permanece desativada. Nenhuma capacidade de rede foi adicionada ao worker e nenhuma restrição existente foi afrouxada.
