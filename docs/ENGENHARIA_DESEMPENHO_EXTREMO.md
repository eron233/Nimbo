# Engenharia de Desempenho Extremo

**Registro de pesquisa — 27/12/2026.** Referências discutidas com Eron a partir de seis vídeos analisados em uma conversa do ChatGPT. Este documento é backlog técnico, não comprovação de implementação, alteração de arquitetura aprovada ou autorização de deploy. Avaliar ganhos reais antes de integrar; manter a linguagem e as fronteiras atuais do projeto.

## Base compartilhada

| Técnica | Aplicação e condições |
|---|---|
| Perfil de CPU, RAM, I/O e rede | Medir primeiro, distinguir gargalo de infraestrutura, alocação, consultas e processamento; registrar cenários, versões e métricas. |
| Reutilização de memória / buffer pooling | Evitar alocações repetidas e reduzir pressão de memória; limites e limpeza correta, sem retenção de dados entre usuários. |
| Zero-copy | Reduzir cópias quando ownership, lifetime e interfaces permitirem; nunca relaxar isolamento para evitar cópia. |
| Batching e concorrência | Agrupar operações/consultas e reaproveitar conexões, controlar filas e backpressure; não perder ordenação, consistência ou responsividade. |
| io_uring e multishot I/O | Referência específica de Linux/kernel e runtime compatível; não é API portátil do Windows, WASM ou Workers. Avaliar apenas onde existe controle do host. |
| PGO | Compilação orientada por perfil de uso real; comparar build normal e otimizado na mesma carga. |
| B-tree/índices e banco embutido | Estudar caminhos de acesso especializados, índices, planos de consulta e custo de round trips. Não trocar o banco por SQLite sem requisitos de concorrência, durabilidade e autorização. |
| Métodos formais (Lean 4) | Especificar modelo, contratos, invariantes e equivalência da otimização; manter Rust/runtime existente. Provas são sobre o modelo, complementadas por testes de integração. |
| Micro-redes neurais | Classificadores/regressores pequenos em casos comprovados; comparar baseline determinística/estatística, medir erro, tempo e memória, evitar coleta desnecessária de dados. |
| Segurança da autenticação | Se houver senha própria, avaliar Argon2id com salt individual e custo calibrado; bcrypt legado apenas quando adequado. SHA-256 isolado não basta para senha. Se o provedor é gerenciado, preservar suas garantias e evitar armazenar senha em duplicidade. |
| Qualidade gráfica eficiente | Quando pertinente, ruído procedural, normal maps, rugosidade, oclusão ambiente, iluminação do céu, sombras suaves, partículas, volumetria, motion blur opcional e color grading; LOD/culling, instancing, atlas de texturas, resolução dinâmica e shaders medidos. Não exigir fotorrealismo nem sacrificar acessibilidade. |

## Referências originais e limites
- [Twelve-dollar server challenge](https://github.com/arjaythedev/twelve-dollar-server-challenge) e [ranking](https://benchmarks.arjaythedev.com/12-dollar-server).
- [Multicore/PostgreSQL challenge](https://github.com/arjaythedev/multicore-server-challenge) e [million-users challenge](https://github.com/arjaythedev/million-users-challenge).
- [Exemplo Lean 4](https://github.com/arjaythedev/twelve-dollar-server-challenge/tree/main/submissions/lean-derive-hargup).
- [OWASP Password Storage Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html).

Na análise original, o desafio de 1 vCPU/2 GB/SQLite reportou a implementação Rust com 310 mil usuários virtuais, cerca de 29.284 requisições/s e 1.114 MB de RAM. São números do benchmark relatado, não medições independentes neste projeto; usuários virtuais com pausas não equivalem a jogadores ativos, pedidos ou leitores reais. A rede neural XOR foi reproduzida no exemplo do vídeo, não demonstra IA de produção. Um Reel do Instagram não ficou acessível; não atribuir conteúdo não inspecionado a ele. Verificar licença, manutenção, compatibilidade e fontes antes de copiar qualquer código.

## Método de validação

1. Estabelecer baseline e carga representativa em ambiente isolado, dados fictícios e mesma máquina/versão.
2. Identificar o gargalo com evidência; implementar uma mudança pequena por vez e preservar alternativa/reversão.
3. Comparar latência p50/p95/p99, throughput, memória completa, CPU, fila, custo e erros conforme a natureza do projeto; registrar configuração, número de rodadas e variabilidade.
4. Confirmar equivalência funcional, autorização, privacidade, acessibilidade e aparência. Testar uso real quando disponível, não apenas compilação.
5. Não promover candidato sem critérios de aceite e revisão. Não iniciar tráfego de carga ou deploy de produção por este registro.

## Aplicação ao Nimbo — prioridades

**P0: navegação segura e utilizável no Windows x64.** Servo/isolamento, compatibilidade e visual são requisitos, não podem ser comprometidos para bater números. Validação de páginas locais e laboratório não equivalem à web pública.
- Medir e atacar árvore inteira de processos: custo por aba, cópias de texturas/buffers e mensagens, alocações do motor, reutilização de memória, suspensão responsável e cache por perfil. Preservar rascunhos, downloads, sessão, modo privado e origem; não reduzir custo desativando isolamento de site.
- Windows: estudar I/O assíncrona nativa quando suportada (não implementar io_uring Linux diretamente); agrupar operações IPC sem perder ordenação. PGO competitivo no binário nativo somente após jornada real.
- Métodos formais: invariantes de escopo de origem, capacidade/revogação, separação de perfil e privado, autenticação de canal e downloads. Senhas: cofre nativo/credenciais protegidas, não armazenar texto puro ou SHA-256 isolado.
- UI: Folio como referência visual e fluxo, acessibilidade e responsividade; eliminar trabalho de renderização desnecessário, não remover identidade visual. Micro-classificador local para conteúdo só se comprovar ganho sem telemetria comportamental.
- Aceite: mesma máquina Windows, mesmas páginas leves/pesadas, perfis equivalentes, 1/3/5/10 abas, cold/warm, árvore total privada/RSS, CPU, energia, latência e aparência. Metas anteriores de 100/300/500 MB são alvos para cargas específicas, não garantia. Não retomar código enquanto projeto estiver pausado.
