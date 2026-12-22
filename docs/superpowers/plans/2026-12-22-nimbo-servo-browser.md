# Nimbo sobre Servo — plano de implementação

> Execução direta nesta sessão, conforme autorizado pelo mantenedor.

**Objetivo:** navegador com janela, abas e páginas reais renderizadas pelo Servo, com sites externos bloqueados até o isolamento no Windows.

**Arquitetura:** biblioteca `nimbo` com módulos puros e testáveis; binário `nimbo` com winit + egui sobre a mesma superfície gráfica do Servo.

**Design:** [2026-12-22-nimbo-servo-browser-design.md](../specs/2026-12-22-nimbo-servo-browser-design.md)

## Pontos de atenção

- Entrada ambígua na barra (`localhost:3000`, `a.b c`, `javascript:`) nunca executa script nem vira URL errada.
- Arquivo de perfil corrompido não impede abrir o navegador nem é apagado em silêncio.
- Redirecionamento e sub-recurso externo também passam pelo bloqueio, não só o endereço digitado.
- Queda do processo de uma página não derruba a janela.
- Fechar a última aba e reabrir recupera o endereço certo.

## Tarefas

- [x] 1. `address.rs`: `resolve(input, engine) -> Destination`; testes de URL, pesquisa e esquemas proibidos.
- [x] 2. `gate.rs`: `check(url, public_web) -> Verdict`; testes de loopback, disfarces de host e esquemas.
- [x] 3. `shield.rs`: `Shield::blocks(url, source, kind) -> bool` com `adblock`; testes de bloqueio, exceção por site e primeira parte.
- [x] 4. `profile.rs`: ajustes, favoritos, histórico e sessão em JSON com gravação atômica; testes de ida e volta, corrupção e limites.
- [x] 5. `tabs.rs`: modelo de abas, reabertura e seleção de abas a suspender; testes.
- [x] 6. `browser.rs`, `input.rs`, `ui.rs`, `main.rs`: janela, delegado do Servo e atalhos do Chrome.
- [x] 7. Prova automática: servidor local, página com CSS e JavaScript, captura de tela, bloqueio de anúncio e de site externo.
- [ ] 8. CI Windows e Linux, medição de memória e README atualizado. (README e primeira medição no Linux feitos; CI em validação.)
