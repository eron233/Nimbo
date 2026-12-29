# Nimbo para desktop

Janela do navegador sobre o motor Servo. Requer Rust 1.95; a primeira compilação é longa, pois inclui o Servo.

```sh
cargo run --release --locked -- http://localhost:3000
cargo test --release --locked
```

- `--private`: usa perfil e armazenamento temporários, sem persistir histórico do perfil nem cache HTTP em disco. As provas cobrem duas sessões sintéticas independentes; não implicam ausência de todos os arquivos temporários do processo.
- `--profile PASTA`: onde ficam favoritos, histórico, ajustes e dados de sites.
- Listas extras de bloqueio: arquivos `.txt` na pasta `filters` do perfil.

No Windows, o Nimbo desenha com Direct3D 11 por meio do ANGLE. `windows/package.ps1` reúne `nimbo.exe` com `libEGL.dll` e `libGLESv2.dll`, que precisam ficar na mesma pasta; `windows/smoke.ps1` abre esse pacote e confere a tela.

## Memória

- Só as páginas a um passo de distância no histórico da aba ficam vivas; voltar mais do que isso recarrega a página, e o que foi digitado nela se perde.
- A coleta de lixo do JavaScript roda mais cedo que no padrão do Servo.
- A interface espera por eventos e prazos necessários, não executa uma animação contínua quando ociosa.
- A suspensão automática e o comando do menu **Suspender abas em segundo plano** descartam apenas views elegíveis: abas ativas, fixadas, com mídia, edição detectada, carregamento, navegação, download, permissão ou diálogo pendente são preservadas. Ao selecionar uma aba suspensa, o endereço é recarregado; não é uma garantia de preservar o estado de JavaScript ou formulário não detectado. Notificações de URL na mesma view (incluindo pushState, replaceState e fragmentos) não apagam mais o sinal de edição detectada: ele permanece até a substituição da view, protegendo rascunhos de aplicações de página única. Isso pode manter mais abas em memória quando não há prova da perda do formulário; os testes de estado e a [regressão real no Windows](https://github.com/eron233/Nimbo/actions/runs/51912858372) passaram. O impacto de RAM/CPU dessa alteração ainda precisa ser medido em Windows. O zoom por aba agora é preservado pelo estado/session JSON, inclusive quando a view é descartada. [CI Windows `0865557`](https://github.com/eron233/Nimbo/actions/runs/51894482022) verificou a régua de 186 px após suspensão/reinício e a outra aba em 140 px (100%).

Efeito medido em Linux virtual, depois de 15 páginas pesadas na mesma aba, em memória privada da árvore de processos: de 714 MiB para 302 a 316 MiB. Uma página que cria objetos sem parar gastou de 7% a 15% mais CPU. Os limites ficam em `limit_memory`, em `src/engine.rs`.

## Código de terceiros alterado

`vendor/surfman` é o surfman 0.14.0 com uma mudança em `src/angle/connection.rs`: sem ela, um PC só com vídeo Intel pode desenhar pelo processador. Exemplos e documentação do pacote original foram retirados.

## Sites externos

Desde 28/12 o Nimbo abre a internet pública dentro de uma caixa do Windows (AppContainer). O primeiro `nimbo.exe` vira o intermediário: cria uma caixa por perfil, dá a ela só a permissão de internet (o Windows bloqueia este computador e a rede local), prende o navegador num job que morre junto com o intermediário e passa ao navegador apenas a pasta do perfil. O navegador confere o próprio token antes de liberar a rede pública. Arquivos fora do perfil (importar, exportar, salvar download) e o cofre de senhas, que agora fica em `%LOCALAPPDATA%\Nimbo\Cofres`, passam pelo intermediário por um canal com limites de tamanho, sempre com a janela de escolha do Windows.

- [CI `abe290a`](https://github.com/eron233/Nimbo/actions/runs/52264846161), tudo no Windows real e dentro da caixa:
  - negados: ler e gravar arquivo do usuário, abrir o intermediário, loopback, rede local, abrir programa e ler o ambiente; a internet funciona;
  - `https://example.com` abre no navegador isolado, que fecha junto com o intermediário quando este morre e, ao fechar a janela, os dois saem com código 0;
  - download de verdade: salvar (bytes idênticos e marca de internet), cancelar, recusar e não sobrescrever arquivo existente;
  - importação de histórico e de favoritos HTML pela janela de abrir do intermediário, com cancelamento, e janela privada sem importação;
  - o cofre antigo que estava dentro do perfil é movido para fora do alcance da caixa.
- Dois defeitos só apareciam dentro da caixa e foram corrigidos: o navegador e o intermediário esperavam um pelo outro quando a janela de salvar abria (`broker::call` agora continua tratando as mensagens da janela) e o navegador não saía ao fechar a janela, porque o Servo criava o roteador IPC só para desligá-lo (ver `vendor/servo-constellation/README-NIMBO.md`).
- Limites conhecidos: as páginas rodam num só processo dentro da caixa, então um site não fica isolado de outro; salvar e remover senha no cofre e exportar favoritos ou histórico passam pelo mesmo canal, mas não têm teste de interface dentro da caixa; extensões ficam fora desta versão.
- `NIMBO_SEM_ISOLAMENTO=1` volta ao laboratório antigo (só loopback). Se a caixa não puder ser preparada, o Nimbo abre nesse modo e avisa.
- `NIMBO_DIAGNOSTICO=1` grava `nimbo-diagnostico.log` na Temp do processo (dentro da caixa, `%LOCALAPPDATA%\Packages\<contêiner>\AC\Temp`) com o console das páginas, avisos do Servo, travamentos e os endereços pedidos, sem query. Só para perfis de teste.

Histórico do laboratório: somente o laboratório loopback deste computador estava autorizado. O recurso experimental `public-web` não deve ser distribuído: mesmo quando compilado, o transporte HTTP(S)/WebSocket vendorizado continua limitado ao loopback. As provas AppContainer e do transporte IPC upstream são isoladas; ainda não demonstram que o processo de conteúdo completo do Servo ou todos os seus canais de runtime estejam devidamente protegidos. O laboratório de ciclo de vida agora distingue término, timeout e falha do Windows e evita terminar novamente um filho já encerrado; a [CI Windows `bec6746`](https://github.com/eron233/Nimbo/actions/runs/51897218292) confirmou a saída cooperativa e reutilização da instância (15 testes aprovados). A prova de bootstrap deliberadamente interrompida antes dos scripts não demonstra fechamento normal do Servo.

O renderer não recebe acesso direto a caminhos locais ou seleção de arquivos; a interface confiável tem diálogos próprios. Redirecionamentos são avaliados pelo endereço corrente no Servo-net e o interceptor falha fechado, mas isso não é um broker de rede autenticado por origem.

## Limites conhecidos do Servo 0.9

- A correção da URL corrente de redirecionamento e o bloqueio de arquivos já estão no código vendorizado; o teste de integração em Windows local passou no commit `8a810f7`; isso não prova isolamento de sites públicos.
- Uma página que cai em segundo plano só é percebida na interação seguinte.
- Fora do Windows, encerrar o navegador à força deixa os processos das páginas abertos.
- `take_screenshot` às vezes nunca responde; os testes leem os pixels desenhados.
- Downloads experimentais: no laboratório, somente GET de navegação top-level loopback (dentro da caixa também sites públicos, com a janela de salvar e o arquivo no intermediário) com resposta HTTP 200 attachment, tamanho declarado/chunked sem encoding, até 128 MiB; consentimento nativo e caminho selecionado em NTFS local fixo, sem sobrescrever nem abrir automaticamente; proteção por handles e marca de origem (MOTW) verificadas no Windows. [QA de 26/12, `8a810f7`](https://github.com/eron233/Nimbo/actions/runs/51885349258): salvar bytes com SHA-256 e MOTW, cancelar, recusar e preservar arquivo existente passaram, uma requisição por caso. Não é download manager geral.
- Cofre DPAPI Windows em `%LOCALAPPDATA%\Nimbo\Cofres`, fora do perfil, com cadastro manual consentido, sem importação de senhas ou autopreenchimento. Importação de favoritos Chrome/Edge e troca explícita de favoritos HTML/histórico JSON; sem importar cookies, tokens ou sessões. Importação gráfica e cancelamento com dados sintéticos passaram em `8a810f7`. [CI `0865557`](https://github.com/eron233/Nimbo/actions/runs/51894482022): 98 testes Rust e 10/10 categorias Windows passaram na mesma rodada (repetido em [`bec6746`](https://github.com/eron233/Nimbo/actions/runs/51897218333)), incluindo perfis independentes (cookie/localStorage, persistência, recusa de duplicado e modo privado) e pacote portátil, com três abas restauradas e modo privado independente. A falha intermitente da primeira janela observada em `ebecb13` não ocorreu nas três rodadas aprovadas; sua causa ainda não foi comprovada. Na época, a navegação pública ficava bloqueada; veja Sites externos para o estado atual.
- Extensões ficam fora desta versão (decisão de 28/12): o Servo não roda extensões do Chrome. O bloqueador de anúncios embutido continua ativo.
- A busca na página roda dentro da própria página: um site malicioso pode ver o texto buscado e falsear a contagem. Não alcança quadros (`iframe`).

- Sugestões locais de favoritos/histórico na barra de endereço: setas percorrem opções, Enter abre a selecionada, editar a consulta ou cancelar limpa a seleção. A [CI Windows `7bdeb31`](https://github.com/eron233/Nimbo/actions/runs/51900396080) aprovou 101 testes Rust e comprovou título/pixels/GET da opção selecionada e preservação das três abas originais. A mesma rodada aprovou oito de dez categorias gráficas: suspensão sem aviso/reload; Salvar falhou antes de enviar o URL, por mudança de janela/foco. Cancelar, recusar e preservar arquivo existente passaram. A revisão do harness, sem alterar o navegador, passou em [`683fdf3`](https://github.com/eron233/Nimbo/actions/runs/51903474304) com dez categorias e 101 testes Rust; a aba elegível recarregou preservando zoom de 186 px; os quatro casos de download passaram. Na rodada seguinte, [`66773a1`](https://github.com/eron233/Nimbo/actions/runs/51906500367), Salvar falhou antes do GET porque a janela inicial mudou; as outras três variantes e nove categorias passaram. A seleção da janela de startup espera três observações estáveis; a [CI `6bce9f8`](https://github.com/eron233/Nimbo/actions/runs/51909700034) confirmou novamente os quatro casos e dez categorias gráficas.

### Última validação Windows (26/12/2026, 05h30 BRT)

A [CI desktop `1903e4b`](https://github.com/eron233/Nimbo/actions/runs/51919240847) aprovou 105 testes Rust (96 biblioteca, 9 binário) e as dez categorias práticas na mesma revisão. O [artifact](https://github.com/eron233/Nimbo/actions/runs/51919240847/artifacts/17900448665) contém resultados de duas janelas privadas, cada uma com seu estado inicial esperado, sem cache HTTP em disco na raiz TEMP/TMP sintética durante ambas as sessões e após os encerramentos; o perfil privado declarado não foi criado. A falha anterior de startup não ocorreu nessa rodada; não atribuir sua causa à correção do cache sem prova. A [CI de isolamento `1903e4b`](https://github.com/eron233/Nimbo/actions/runs/51919240759) aprovou 19 testes e os recortes IPC isolados. O motor completo ainda não utiliza o transporte restrito em todos os canais de runtime. Esse trecho é anterior à caixa de 28/12; não há lançamento de uso diário.
