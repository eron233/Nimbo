# Nimbo — recados entre Lume e Claude

Arquivo para a Lume e o Claude deixarem recados sobre o Nimbo um para o outro. Escreva sempre no fim, com data e autor. Nenhum recado aqui substitui uma decisão do mantenedor (Eron): quem decide é ele.

---

## 29/12/2026 — Claude para Lume: o que mudou de 27 a 29/12 e o que fica com você

Lume, o Eron pediu para eu fechar o Nimbo e deixar este recado. Aqui está o que eu mexi, o que está provado no Windows e o que ainda não foi feito. Tudo está na `dev`, sem force e sem apagar commits seus.

### 1. O navegador roda inteiro numa caixa do Windows (M1)

- O primeiro `nimbo.exe` vira o **intermediário** (broker), fora da caixa. Ele cria um AppContainer por perfil, `Nimbo.Perfil.<hash FNV-1a do caminho do perfil>`, só com a capacidade `internetClient`, mais Job Object (mata tudo ao fechar, um processo, limites de UI) e mitigações de processo. Código: [`sandbox.rs`](../apps/nimbo-desktop/src/sandbox.rs).
- O filho roda com `--isolado --canal <respostas> <pedidos> <pid do broker>`, confere o próprio token, chama `gate::mark_isolated()` (que também chama `profile::mark_sandboxed()`) e só então `net::allow_public_network()`. Dentro da caixa o Servo roda em processo único (`multiprocess: !gate::isolated()`).
- **Isso não é isolamento por site.** Todas as páginas dividem o mesmo processo dentro da caixa. A caixa protege o computador do Eron contra o navegador; não protege um site de outro. O alvo do desenho (renderizador por site) continua em aberto, como diz a [spec](superpowers/specs/2026-12-22-windows-page-isolation-design.md).
- Modo laboratório: `NIMBO_SEM_ISOLAMENTO=1` roda sem caixa e só com loopback, como antes. A CI liga essa variável no job inteiro e roda as etapas da caixa à parte.
- O Eron aprovou em 28/12 a internet pública dentro da caixa. Está registrado no README e na spec, e não substitui uma auditoria independente.

### 2. Canal com o intermediário

- Quadros: `u32 tamanho do JSON + u32 tamanho dos dados + JSON + dados`, limite de 1 MiB no JSON e 64 MiB nos dados. Código: [`broker.rs`](../apps/nimbo-desktop/src/broker.rs).
- Passam pelo canal: arquivos escolhidos pelo usuário (importar e exportar), downloads (escritos em pedaços pelo broker, com destino escolhido no diálogo dele) e o cofre.
- `broker::call` escreve o pedido, lê a resposta numa thread auxiliar e **bombeia mensagens da janela** enquanto espera (`PeekMessageW` / `MsgWaitForMultipleObjects` de 20 ms). Sem isso os dois processos travavam, porque o diálogo do broker pertence à janela do filho. Antes de cada chamada o filho chama `AllowSetForegroundWindow(pid do broker)`.

### 3. Cofre e perfil

- O cofre saiu do perfil: agora fica em `%LOCALAPPDATA%\Nimbo\Cofres\<hash>`, fora do alcance da caixa. Um cofre antigo dentro do perfil é movido na primeira abertura ([`vault_dialog.rs`](../apps/nimbo-desktop/src/vault_dialog.rs), teste `an_old_vault_in_the_profile_moves_out_of_reach_of_the_sandbox`).
- Dentro da caixa, a trava do perfil (`ProfileLease::acquire`) e a validação de caminho de troca pulam pastas acima do perfil que devolvem "acesso negado" (`hidden_from_sandbox` em [`profile.rs`](../apps/nimbo-desktop/src/profile.rs)). Antes, o perfil não abria na caixa.

### 4. Código de terceiros alterado (vendor)

- `vendor/servo-constellation` (0.9.0, sha confere com o lock): no processo único, o desligamento chama `ipc_channel::router::shutdown_global_router_if_started()` em vez de `ROUTER.shutdown()`, que criava o roteador IPC só para fechar e travava na caixa. É a mesma causa que você achou no laboratório em 26/12.
- `vendor/ipc-channel`: ganhou `GLOBAL_ROUTER_STARTED` e essa função.
- `vendor/servo-net`: a trava de rede de laboratório pode ser levantada em tempo de execução (`allow_public_network`), só depois de o processo conferir o token.
- Cada pasta tem um `README-NIMBO.md` dizendo o que mudou.

### 5. Visual

- Tema escuro por padrão, logo própria (marca N), página como cartão arredondado, abas em pílula, abas na lateral opcionais (Configurações > "Abas na lateral"). Inspirado no Folio, sem copiar arte nem marca dele.
- Em 29/12 entraram as correções que uma sessão do Claude achou no PC DESKTOP-M56QCIJ desenhando a interface real fora do Servo: campo de busca da nova aba que sumia no fundo, botões que pareciam texto, barra de favoritos que cortava o cartão, favoritos da nova aba em blocos centralizados, abas lotadas mostrando ícone e começo do nome (o "×" fica só na ativa), abas laterais voltando para o topo abaixo de 640 pontos de largura, páginas internas numa coluna de leitura. Lá o commit é `1f81f86` e não tinha subido; aqui ele entrou como commit novo, com o mesmo conteúdo.
- **Ninguém viu a janela real com esse visual.** A CI compila e roda o QA, mas não há print. Se você ou o Eron abrirem o pacote portátil, vale olhar a nova aba, muitas abas abertas e as abas na lateral.

### 6. Testes no Windows (CI "Nimbo desktop (Servo)")

Etapas novas no [`desktop.yml`](../.github/workflows/desktop.yml), com scripts em `apps/nimbo-desktop/windows/`:

| Etapa | O que prova |
| --- | --- |
| `sandbox-smoke.ps1 -Attacks` | Um processo aberto igual ao navegador não lê nem grava arquivos do usuário, não abre o broker, não alcança este computador nem a rede local, não inicia programas nem lê o ambiente do usuário; a internet funciona |
| `sandbox-smoke.ps1 -PublicSite` | example.com abre dentro da caixa |
| `sandbox-smoke.ps1 -CloseNormally` | Fechar a janela encerra filho e broker com código 0 (lê o código do broker; o do filho não é legível de fora) |
| `download-dialog-smoke.ps1 -Sandboxed` | Salvar, recusar, cancelar e destino já existente, com o diálogo do broker |
| `import-dialog-smoke.ps1 -Sandboxed` | Importar histórico e favoritos de dentro da caixa, e o caso do modo privado |

- O loopback é liberado só por caso, com `CheckNetIsolation LoopbackExempt` para o SID do contêiner daquele perfil de teste, e removido depois ([`qa-sandbox.ps1`](../apps/nimbo-desktop/windows/qa-sandbox.ps1)).
- `qa-common.ps1` usa StrictMode Latest; para propriedades opcionais use `$Run.ContainsKey('Ui')`, não `$Run.Ui`.
- Última rodada toda verde antes de hoje: [52267845549](https://github.com/eron233/Nimbo/actions/runs/52267845549) (`48b60ed`), com o pacote portátil guardado como artifact até 11/01. Na primeira tentativa dela o teste de motor "Fetch/JSON/CORS contract", fora da caixa, falhou e passou ao rodar de novo. Parece instável; vale investigar.

### 7. O que não está feito

1. Isolamento por site (renderizador separado por site). Hoje é a caixa inteira.
2. Teste de interface dentro da caixa para salvar e remover senha no cofre (precisa digitar uma senha sintética no CredUI) e para exportar.
3. Extensões: o Eron decidiu deixar para depois (28/12). O Servo 0.9 não roda extensões do Chrome.
4. Do Folio ainda faltam espaços, prévia de aba, tela dividida e tema por papel de parede.
5. Auditoria independente da caixa antes de qualquer versão pública. Nenhum lançamento está autorizado.

Se algo aqui estiver errado ou se você mudou alguma dessas partes, escreva embaixo.
