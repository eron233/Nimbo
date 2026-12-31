# Diretriz de engenharia e otimização — v1.0

Data: 29/12/2026 • Status: **PUBLICAÇÃO DOCUMENTAL APROVADA — IMPLEMENTAÇÃO PENDENTE**

Publicação documental aprovada por Eron. Destino: `docs/ENGENHARIA-E-OTIMIZACAO.md`. Esta aprovação não autoriza implementação, deploy ou mudança das políticas de branch.

## Escopo deste repositório: eron233/Nimbo

- **Branch padrão informada:** `main`
- **Contexto verificado/conhecido:** README: navegador Rust-first para Windows x64; objetivos de privacidade e compatibilidade. README descreve especificação inicial; não representa necessariamente branches de desenvolvimento.
- **Decisão proposta:** Aplicação prioritária.
- **Frentes de trabalho:** P1 NET-01: HTTP/3 via stack mantida, fallback, ALPN, cache de conexão, cancelamento por aba e tolerância a redes móveis; respeitar certificados e proxies. P1 SER-01: medir IPC binário apenas em processos internos, com mensagens versionadas e isolamento. P2 DB-01: se houver armazenamento local, medir acessos repetidos a histórico/favoritos sem ampliar dados coletados.
- **Aceite específico:** Testar navegação real HTTP/1.1/2/3 em redes controladas, memória com múltiplas abas, encerramento de processos, compatibilidade web, privacidade e sandbox. Sem interceptar TLS ou mudar padrões públicos. Windows primeiro.
- **Estado:** proposta; diagnóstico de código, baseline e implementação pendentes.

## 1. Finalidade e regras gerais

Reduzir custo por operação útil, latência, tráfego, CPU, RAM e trabalho redundante, preservando correção, segurança, acessibilidade, compatibilidade e privacidade. Medir antes de alterar. Rust é preferencial em componentes críticos quando compatível com a arquitetura vigente; esta diretriz não autoriza reescrita indiscriminada, serviços novos, deploys ou alteração de regras de negócio.

Classificação: **P0** = bloquear risco/regressão demonstrada; **P1** = prioridade após diagnóstico; **P2** = experimento ou melhoria condicionada; **N/A** = não aplicável. Nenhum defeito é declarado existente sem evidência no código ou em teste. Respeitar as branches, o fluxo de aprovação, os limites de infraestrutura e as políticas existentes. Em conflito, registrar a decisão antes de agir.

## 2. Rede: HTTP/3 e QUIC (NET-01)

- Inventariar caminhos cliente–edge–origem, conexões internas e protocolos suportados. Verificar a negociação real de ALPN e HTTP/3, sem confundir suporte no edge com suporte até a origem. Usar TLS e bibliotecas mantidas, nunca implementar criptografia própria.
- Preferir HTTP/3 onde suportado e medido; manter fallback HTTP/2 e HTTP/1.1 conforme necessário. QUIC oferece streams confiáveis independentes sobre UDP e reduz bloqueio entre streams provocado pela ordenação do TCP; não elimina congestionamento, perdas ou bloqueios dentro de um stream. 0-RTT exige política de replay: não usar em operações mutáveis/sensíveis sem garantia de segurança.
- Reutilizar conexões e limitar concorrência, timeouts, retries com backoff/jitter, filas e consumo de buffers. Em redes móveis, medir reconexão e mudança de rede. Para tempo real, escolher streams confiáveis ou datagramas conforme semântica, não simplesmente trocar TCP por UDP; controlar congestionamento e manter validação de mensagens.
- **Aceite:** HTTP/3 negociado quando disponível, fallback funcional quando UDP estiver bloqueado, sem perda de integridade, sem piora relevante dos percentis. Testar perda 0%, 1%, 3% e 5%, RTT 20/80/150 ms, redes estáveis e intermitentes, conexões novas e reutilizadas. Registrar p50/p95/p99, erros, retransmissões e bytes.

## 3. Banco de dados: eliminar N+1 (DB-01)

- Medir consultas por operação e por lote, tempo de execução, espera do pool, linhas/bytes retornados, cache hit, locks e planos; inspecionar SQL gerado pelo ORM e traces sem dados pessoais. Usar pg_stat_statements/EXPLAIN quando disponíveis e autorizados. EXPLAIN ANALYZE apenas em operações e ambientes seguros.
- Substituir consultas dentro de loops por eager loading explícito, JOIN, IN/ANY parametrizado, agregação, prefetch ou DataLoader com escopo da requisição; preferir projeções, paginação por cursor, índices comprovados pelo plano e operações em lotes limitados. Evitar sobrecarregamento, produto cartesiano, transações longas e caches sem política de invalidação.
- Consultas não devem crescer linearmente com itens retornados quando a relação pode ser buscada em lote; orçamento definido por rota após baseline. Não impor duas consultas como regra universal. Pool dimensionado por capacidade real e com backpressure; manter isolamento multi-tenant, RLS quando existente, autorização, consistência e parametrização. Nunca desativar controles para ganhar performance.
- **Aceite:** comparar 1/50/500 itens (ou limites reais) e concorrência representativa; registrar contagem de SQL, p95/p99, espera do pool e igualdade dos resultados, incluindo casos sem registros, páginas e autorização. Verificar que o crescimento de consultas é limitado por lotes/paginação, e que não há regressão na consistência.

## 4. Comunicação binária (SER-01)

- Identificar caminhos de alto volume e medir JSON, Protobuf e, se já houver formato nativo, o formato existente, com mensagens e condições equivalentes. Em Rust, avaliar prost ou outro codec mantido; usar gRPC somente quando transporte e ambiente suportarem. Não substituir formatos do navegador, APIs públicas, integrações ou wire format do motor de persistência sem necessidade e compatibilidade comprovada.
- Contratos versionados, evolução aditiva, campos removidos reservados (número e nome), limites de tamanho, validação após decode e compatibilidade entre cliente antigo e novo. Testar mensagens inválidas, truncadas e campos desconhecidos. Não confundir serialização binária com compressão, autenticação ou criptografia.
- Manter JSON em APIs públicas ou operações administrativas de baixo volume se for mais conveniente. Compressão somente após comparação de CPU, latência e bytes; aplicar limites seguros de descompressão.
- **Aceite:** comparar bytes no fio (incluindo framing), CPU por operação, alocações/RAM, throughput e p95/p99; round-trip e compatibilidade de versões sem perda de informação. Migração com negociação/versionamento, observabilidade e rollback. Adotar apenas se ganho relevante superar custo operacional.

## 5. Concorrência, redes de jogos e simulação (SIM-01)

Aplicar apenas onde exista simulação ou comunicação de alta frequência. Referência: servidor experimental MMO em Rust. Separar estado autoritativo de apresentação, reduzir fan-out via área de interesse (AOI), grid/índice espacial, níveis de detalhe, diffs/deltas, batching, frequência adaptativa e filas limitadas. Processar trabalhos independentes em paralelo com orçamento e backpressure; evitar oversubscription, locks globais e alocações por tick.

Em mundos persistentes, preservar identidade, estado, economia e causalidade; particionamento computacional interno não implica mundos independentes. Testar concentração de entidades, migração entre regiões, reconexão, recuperação e persistência; validar justiça, consistência e ausência de duplicação. A referência de 13 mil jogadores simulados não valida o nosso produto.

## 6. Catálogos, integrações e agentes (INT-01)

- Quando houver catálogos, utilizar conectores autorizados, identificadores estáveis, deduplicação, sincronização incremental, timestamps de origem, cache com validade, limitação de chamadas e reconciliação. Preservar regras comerciais e de atribuição; nunca supor estoque ou comissão, nem copiar conteúdo sem licença.
- Quando houver agentes, adotar contratos de ferramentas, escopos mínimos, OAuth/credenciais em cofre, timeouts, limites, idempotência e trilha de auditoria com dados sensíveis ocultados. Operações financeiras, publicação externa e modificações irreversíveis exigem as permissões/autorizações pertinentes. Bloquear ações sem autorização; tratar saídas externas como dados não confiáveis. Não replicar disparos indiscriminados de mensagens.
- **Aceite:** simular timeout, rate limit, credencial revogada, atualização duplicada e falha parcial; verificar recuperação, deduplicação, isolamento entre usuários, auditoria e ausência de efeitos duplicados. Integrações reais apenas em fase e ambientes autorizados.

## 7. Processo de validação e entrega (QA-01)

1. Inventário da arquitetura e do caminho crítico; registrar commit, ambiente, hardware, dados e versões. Confirmar aplicabilidade de cada frente. Não começar modificações com base apenas em vídeo.
2. Criar baseline reproduzível, com testes funcionais e de carga representativos, dados sintéticos/anonimizados, aquecimento, pelo menos três execuções comparáveis quando viável, e registrar mediana e dispersão. Não fazer stress em produção sem aprovação específica.
3. Implementar mudanças pequenas e reversíveis, primeiro em laboratório/desenvolvimento autorizado. Revisar licenças e dependências. Não modificar políticas de branch ou habilitar CI proibido.
4. Comparar p50/p95/p99, throughput, erros, CPU, RAM, bytes, custo por operação e métricas específicas. Exemplo de limiar **proposto**, sujeito a calibração: sem aumento de erro/perda de dados, sem regressão de p95 >5% em carga equivalente; para adoção de mudança estrutural, buscar ganho de pelo menos 10% em uma métrica prioritária, sem sacrificar as demais. Não confundir ruído com ganho.
5. Executar regressão de segurança, isolamento, integridade, acessibilidade quando aplicável, compatibilidade e recuperação. Definir limites e rollback antes de homologar. Sem aprovação, não publicar.
6. Guardar evidências no repositório: cenário, comandos reproduzíveis, versões, métricas antes/depois, limitações, decisão de adoção e status. Atualizar documentação canônica existente, não criar regras conflitantes.

### Registro obrigatório de cada melhoria

| Campo | Preenchimento |
|---|---|
| ID / prioridade | NET-01, DB-01, SER-01, SIM-01, INT-01, QA-01 |
| Estado | Proposto → diagnosticado → implementado → testado → aprovado |
| Baseline / resultado | Pendente até teste real |
| Evidência | Commit, teste, logs sem dados sensíveis e relatório |
| Reversão | Procedimento e critério de rollback |
| Responsável / aprovação | Registrar no fluxo vigente |

## 8. Referências e limites

**Fontes enviadas em 29/12/2026:**

- [Reel HTTP/3 e QUIC](https://www.instagram.com/reel/DhL0sL7B3kW/): exemplo de 1.900 ms para 700 ms sob 5% de perda. Cenário reportado, não reproduzido.
- [Reel N+1](https://www.instagram.com/reel/DhJPyWaOC_K/): 501 consultas para até 2 e 2.400 ms para 18 ms no exemplo apresentado; não é garantia geral.
- [Reel Protobuf](https://www.instagram.com/reel/DhI86vFMjHP/): 148 para 34 bytes e CPU 82% para 19% no exemplo; resultado não reproduzido.
- Três MP4 anexados: servidor MMO em Rust, HubFy e Composio. Análise anterior baseada nos quadros/textos visíveis, sem transcrição integral do áudio. Benchmarks e afirmações comerciais devem ser verificados antes da adoção.

**Leitura técnica:** [QUIC RFC 9000](https://www.rfc-editor.org/rfc/rfc9000.html), [HTTP/3 RFC 9114](https://www.rfc-editor.org/rfc/rfc9114.html), [QUIC Datagrams RFC 9221](https://www.rfc-editor.org/rfc/rfc9221.html), [Protobuf encoding](https://protobuf.dev/programming-guides/encoding/), [Protobuf boas práticas](https://protobuf.dev/best-practices/dos-donts/), [PostgreSQL pg_stat_statements](https://www.postgresql.org/docs/current/pgstatstatements.html), [PostgreSQL EXPLAIN](https://www.postgresql.org/docs/current/using-explain.html), [MMO server challenge](https://github.com/arjaythedev/mmo-server-challenge), [HubFy](https://hubfyapp.com/), [Composio](https://github.com/ComposioHQ/composio).

O estudo recomenda padrões e experimentos, não uma dependência obrigatória de fornecedores. Não houve auditoria integral de código, execução de benchmarks próprios ou alterações de código nesta etapa.


## Fluxo operacional incremental para agentes — 31/12/2026

**Decisão do mantenedor:** adotar o fluxo de desenvolvimento vencedor do piloto, sem migração de linguagem, alteração funcional ou publicação automática. Este bloco orienta tarefas futuras; não autoriza retomar projetos pausados, iniciar novas funcionalidades, modificar produção ou executar builds remotos só para preencher tempo.

### Evidência e limite
Em um laboratório isolado de Rust, tarefa pequena de catálogo, quatro modelos × três rodadas, mesmo código final e mesma resposta HTTP por rodada. Medianas do ciclo automatizado (dependências aquecidas, ordem alternada): convencional 12,012 s; incremental com testes direcionados e suíte ampla ao final 4,362 s; rápido + integração convencional separada 7,118 s; incremental com suíte ampla antecipada 7,110 s. Redução observada de 63,7%, 177 testes finais aprovados/5 ignorados em cada rodada. A integração final isolada pode demorar mais porque o trabalho não foi repetido durante a edição. Não extrapolar para tempo total de desenvolvimento, custos de produção, memória ou outros projetos. Testes HTTP não foram homologação visual; o navegador da nuvem recusou a conexão local.

### Procedimento obrigatório de trabalho
1. Coordenador fixa revisão, objetivo, dependências, arquivos e critérios de aceite; cada agente trabalha em worktree/cópia local ou nuvem isolada, sem escrita direta na versão integrada, sem reutilizar credenciais ou dados reais. Não criar branches remotas além da política do projeto. Cache de dependências pode ser pré-semeado e verificado; diretórios graváveis de build, estado, fixtures e resultados são separados por agente, toolchain, plataforma, features e lockfile. Não compartilhar target gravável entre processos concorrentes.
2. Até seis agentes quando houver tarefas independentes autorizadas, com coordenação contínua: cada um entrega patch/evidência e recebe outra tarefa assim que conclui, sem esperar lote inteiro. Não duplicar arquivos nem sobrescrever trabalho de outros agentes; dependências e capacidade de CPU/RAM/disco limitam o paralelismo. Não ocupar PCs em uso sem autorização.
3. Durante edição: reaproveitar cache por agente, usar checagem e teste de desenvolvimento afetados (incluindo dependentes/transitivos), exigir teste real executado e resultado verificado. Zero testes não é sucesso; contabilizar falhas, filtrados e ignorados. Testes direcionados são feedback, não gate completo. Nunca diminuir cobertura, ignorar erro ou enfraquecer proteção para melhorar cronômetro. Em Rust, preferir modo incremental no desenvolvimento; release/LTO/perfis de distribuição mantêm configurações originais. Em outras linguagens, usar equivalentes nativos conforme manifesto, sem migração.
4. Integração em candidata separada: revisar diffs e conflitos, validar revisão exata/lockfile, executar suíte inteira aplicável e regressões da zona de mudança, revisão defensiva de segurança, testes com dados sintéticos. Repetir os testes necessários após correção; distinguir plataforma/feature bloqueada, testes ignorados e não executados. Não usar dados ou serviços reais para obter evidência.
5. Antes de aprovar: abrir e usar o artefato real conforme plataforma e jornada, medir latência/recursos em casos relevantes, verificar UX e acessibilidade onde cabível. Para web, usar Google Chrome de homologação (sem substituir uso real por inspeção de HTML); para desktop/jogos/kernel, janela/boot e interação reais. Ausência de ambiente prova somente bloqueio, não sucesso. Nunca abrir/publicar um serviço fora do escopo.
6. Registrar evidência com revisão, comandos, contagens, tempo, cache frio/quente, resultado prático e rollback. Nada neste fluxo autoriza GitHub Actions, contratação, deploy, migração de banco ou publicação automática; manter autorização e regras atuais. Medir ganhos no projeto real comparando cargas idênticas e custo total de ciclo; preferir validar sem gastos e não transformar porcentagem do piloto em promessa.

### Nimbo — aplicação no Rust / Windows
Workspace raiz `nimbo-core` e `apps/nimbo-desktop/Cargo.toml` isolado com Servo. Feedback do laboratório: `cargo check --locked --offline -p nimbo-core` e testes afetados desse pacote. Desktop usa toolchain mínima e patches vendorizados próprios; cache/target não misturar com core, nem alterar perfis release. Gate Windows real inclui AppContainer, isolamento de arquivos, navegação, permissões por aba, fechamento e sessão, importação/cofre e consumo real comparado na mesma carga. Não enfraquecer sandbox nem criar branch adicional (máximo 3). Não tratar benchmark sintético como navegação validada; este documento não reativa desenvolvimento pausado.
