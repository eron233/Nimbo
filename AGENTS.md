# Nimbo — instruções permanentes para colaboradores e agentes

## Regra obrigatória de branches

O mantenedor definiu em 2026-12-19: **nunca existir mais de três branches remotas no repositório Nimbo**, contando a branch principal e quaisquer temporárias. Não é obrigatório criar três.

Nomes reservados: `main` (estado integrado), `dev` (implementação) e `validation` (integração e testes). Enquanto houver somente documentação, manter apenas `main`. Criar as demais exclusivamente quando houver necessidade real. Antes de criar qualquer branch, listar todas as branches remotas, incluindo páginas adicionais, e verificar o limite. Não criar branches por agente, tarefa, experimento ou PR. Usar commits de escopo pequeno, issues e worktrees locais (sem publicar refs extras); coordenar alterações concorrentes. Se o limite for atingido, usar uma branch existente. Não apagar branches com alterações não integradas, não reescrever histórico publicado e não contornar o limite. Alterações a esta política exigem autorização do mantenedor.

Fluxo proposto: dev -> validation -> main. Revisar diffs, testes e dependências antes da promoção. A proteção técnica de branches não está configurada por este documento; a regra é processual até que o mantenedor configure controles apropriados.

## Regras de produto

- Rust como linguagem do código próprio de produção; objetivo final de motor independente, sem Chromium/Electron, com dependências não Rust explicitamente inventariadas e sem prometer pureza antes de auditar a distribuição.
- Reproduzir fluxos, atalhos, organização visual e capacidades do Chrome com identidade e ativos próprios. Não afirmar afiliação com Google.
- Sem publicidade própria, venda de dados, perfil comercial, telemetria comportamental ou conta obrigatória.
- Bloqueio nativo de anúncios, rastreadores e pop-ups abusivos por padrão; não prometer detecção perfeita.
- Perfis locais independentes e migração mediante consentimento. Não contornar proteções de credenciais/sessões; nunca incluir dados reais de usuários em commits, fixtures ou logs.
- Segurança, isolamento e integridade têm prioridade sobre benchmarks. Nenhuma navegação externa com motor experimental sem controles mínimos validados. Não distribuir binários não auditados como versão estável.
- Hardware de referência: Windows x64, i3-2120, 8 GB RAM, Intel HD 2000 e SSD; medir compatibilidade gráfica e alternativa por software.
- Registrar decisões, lacunas, testes realmente executados e evidências. Não declarar implementação ou benchmark sem prova. Usar fontes primárias com revisão identificável e preservar licenças.
- Manter README sincronizado com o estado real. O inventário da etapa 1 é o mapa inicial, não uma auditoria exaustiva.
- Agentes podem tomar decisões técnicas reversíveis dentro do escopo; mudanças de licença, segurança de distribuição, exposição de dados ou requisitos fundamentais precisam de revisão.

## Diretriz de eficiência permanente e plataforma (2026-12-21)

- Windows x64 é o único alvo ativo de produto, desenvolvimento de plataforma, homologação e distribuição nesta fase. Suspender novas implementações específicas para Linux, macOS, Android e iOS até decisão posterior do mantenedor. Preservar código portável, histórico e evidências existentes; não remover suporte incidental nem introduzir dependências de outra plataforma sem necessidade.
- Minimizar continuamente RAM, CPU, GPU, VRAM, armazenamento, I/O, rede e energia, independentemente da capacidade do equipamento. Recursos disponíveis não justificam desperdício; eficiência é comportamento padrão em todos os modos.
- Preservar segurança, isolamento, integridade, acessibilidade, conformidade web e funcionalidade. Quando objetivos de consumo e latência conflitarem, medir o custo total e justificar a alternativa escolhida; não prometer consumo imperceptível em qualquer carga.
- Preferir trabalho sob demanda, processamento incremental, filas e caches limitados, reutilização de memória, cancelamento e liberação de recursos ociosos. Não manter trabalho periódico ou dependências sem benefício demonstrado.
- Medir toda a árvore de processos no Windows, inclusive em hardware de referência e máquinas mais capazes, com cargas equivalentes, estado de cache controlado, latência de interação, memória privada/residente, CPU, GPU/VRAM, I/O e energia quando mensuráveis. Metas de RAM e tempo existentes são referências iniciais, não licenças para consumir até o limite. Registrar regressões e justificar trade-offs com evidências.
- Manter o núcleo Rust e os experimentos existentes. Boa permanece candidato experimental; comparar alternativas como Nova com referência V8 em conformidade, segurança, custo de inicialização, memória, energia e desempenho representativo antes de decidir. Não reescrever componentes funcionais por preferência abstrata.
- Concluir as entregas funcionais e seus testes antes de micro-otimizações e refinamentos opcionais; incorporar eficiência e segurança desde a arquitetura. Não declarar vitória sem validação no Windows. A expansão multiplataforma fica fora do escopo ativo.

## Coordenação das seis frentes de implementação (2026-12-21)

O mantenedor direcionou seis agentes ao Nimbo, com foco exclusivo no Windows. Esta divisão define responsabilidades de trabalho, não comprova que executores estejam ativos.

| Frente | Responsabilidade inicial | Evidência mínima |
| --- | --- | --- |
| A1 | Núcleo Rust, abas, navegação, histórico, sessões e recuperação | Testes de estado, cancelamento e regressão no Windows |
| A2 | Motor HTML/DOM/CSS, layout, tipografia e conformidade | Fixtures locais, testes de layout e resultados de conformidade |
| A3 | JavaScript e integração com DOM; avaliar Boa e Nova sem substituição prematura | Testes representativos, compatibilidade e medição comparável |
| A4 | Interface Win32, composição CPU/GPU, entrada e acessibilidade | Smoke nativo e validação funcional no Windows; polimento visual fica para depois |
| A5 | Rede local de laboratório, privacidade, armazenamento e controles de isolamento defensivos | Testes locais e verificação de fronteiras; sem liberar navegação pública antes dos gates |
| A6 | Integração Windows, CI, qualidade e medição de recursos | Builds, testes integrados, evidências por SHA e medições reproduzíveis |

Regras de coordenação: usar a branch dev e worktrees locais quando necessário, sem criar uma branch por agente. Consultar o inventário e as entregas existentes antes de implementar; dividir alterações em escopos pequenos e coordenar arquivos compartilhados. Após terminar uma tarefa e validar seus critérios, assumir a próxima tarefa funcional desbloqueada da fila; não ocupar tempo com melhorias opcionais enquanto houver objetivos pendentes. Quando um bloqueio impedir avanço, registrá-lo e seguir para outra tarefa independente. Não marcar tarefas como concluídas sem evidência. A6 coordena a integração e os gates; cada frente continua responsável pelos próprios testes. Não promover a main sem cumprir o fluxo de validação vigente. A atividade real depende de executores disponíveis e não pode ser inferida deste documento.

## Prioridade operacional de 21/12/2026

- Concentrar as seis frentes no Nimbo em 21/12/2026 (horário de Brasília). Meta: concluir hoje tudo o que for tecnicamente possível, partindo do trabalho existente e sem reiniciar a arquitetura.
- Priorizar implementação funcional e testes, depois correções, refinamento visual e otimizações finais. Segurança, conformidade e integridade não são dispensáveis para cumprir prazo.
- Manter a fila em andamento enquanto houver executores disponíveis: tarefa concluída ou bloqueada deve liberar a frente para outra tarefa independente. Registrar por área o que foi implementado, testado, pendente ou bloqueado, com evidências.
- A partir de 22/12, a prioridade geral do mantenedor passa à correção e homologação do Fudmix para o lançamento planejado de 26/12/2026. Pendências do Nimbo permanecem registradas e não devem ser declaradas concluídas por causa do prazo.
- Nenhum lançamento público do Nimbo é autorizado por esta meta diária; os critérios de distribuição e segurança anteriores continuam obrigatórios.

## Localização do trabalho

- [README](README.md): visão, requisitos e roadmap.
- [Recados entre Lume e Claude](docs/CONVERSAS_LUME_CLAUDE.md): o que cada agente mudou, o que está provado e o que fica pendente.
- [Etapa 1 — inventário Chromium](docs/architecture/01-chromium-inventory.md): mapa de subsistemas, interfaces e próximos passos.


## Fluxo de trabalho incremental aprovado — 31/12/2026
Antes de iniciar a tarefa, consultar [docs/ENGENHARIA-E-OTIMIZACAO.md](docs/ENGENHARIA-E-OTIMIZACAO.md), seção **Fluxo operacional incremental para agentes**, incluindo a aplicação específica deste repositório. Trabalhar em cópia isolada por agente, preservar lockfile e separar caches/targets graváveis; aproveitar feedback rápido e testes afetados durante edição. O coordenador atribui a próxima tarefa quando cada agente entrega, sem aguardar um lote, evitando sobreposição. Teste direcionado ou zero testes nunca equivale a aprovação. Antes de integrar, executar a suíte completa aplicável, revisar segurança defensiva e validar o produto real conforme plataforma (Chrome para web, janela/boot para desktop/jogo/kernel), com evidências e rollback. Não reduzir critérios, trocar linguagem, disparar CI/deploy ou retomar projeto pausado por esta diretriz; prevalecem as regras de autorização e branches já existentes.
