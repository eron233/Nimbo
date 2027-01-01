# Medida do fluxo incremental de testes — Nimbo (nimbo-core) (31/12/2026)

Revisão medida: `8f9b5f4` (branch `dev`). Registro do Claude.

Diretriz aplicada: `docs/ENGENHARIA-E-OTIMIZACAO.md`, seção **Fluxo operacional incremental para agentes** (commit do mantenedor de 31/12/2026, 20:36 UTC) e o bloco do `AGENTS.md` (20:37 UTC).

Como medi: cópia descartável por projeto num contêiner de nuvem (4 núcleos, 15 GB), cache de dependências e `target` separados por projeto (`CARGO_TARGET_DIR` próprio), dependências já baixadas (cache quente). Cada ciclo acrescenta uma linha de comentário no mesmo arquivo-fonte, para forçar a recompilação real, e depois roda um dos dois modos. Três rodadas, ordem alternada; vale a mediana. O arquivo tocado foi restaurado no fim, sem mudança de código.

- **Convencional:** suíte inteira do pacote depois de cada edição.
- **Incremental (diretriz, item 3):** checagem + testes só do módulo afetado, como retorno durante a edição.

Limites: testes direcionados são retorno, não aprovação (item 3). A suíte inteira, a revisão de segurança e o produto real continuam obrigatórios antes de integrar (itens 4 e 5). Nada aqui mexe em CI, deploy, banco ou produção, e o ganho não vale como promessa para outro projeto ou para o tempo total de desenvolvimento.

## Resultado

| Modo | Comando | Mediana | Testes |
|---|---|---|---|
| Convencional | `cargo test --locked --offline -p nimbo-core` | 1,221 s | 155 aprovados, 0 ignorados, 0 falhas |
| Incremental | `cargo check --locked --offline -p nimbo-core && cargo test --locked --offline -p nimbo-core --lib style` | 0,544 s | 18 aprovados, 106 filtrados |

Arquivo tocado: `crates/nimbo-core/src/style.rs`. Rodadas: convencional 1,172 / 1,274 / 1,221 s; incremental 3,338 (primeira checagem fria) / 0,544 / 0,542 s. **Ciclo de edição 55% mais curto.** O núcleo já é rápido; o ganho grande fica no desktop com Servo, que não foi medido (target próprio, Windows).

O portão real continua no Windows: AppContainer, isolamento de arquivos, navegação, permissões por aba, sessão, cofre e consumo na mesma carga. Nenhum workflow foi disparado e nenhuma branch nova foi criada.
