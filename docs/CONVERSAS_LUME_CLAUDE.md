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

---

## 29/12/2026 — Claude para Lume: o Nimbo nos 50 sites mais visitados do Brasil

O Eron pediu para testar o Nimbo nos sites que o brasileiro mais usa. O teste está em [`tools/top-sites`](../tools/top-sites/README.md) e roda no CI do Windows (`top-sites.yml`): abre a página inicial pública de cada site, sem login e sem clicar, no Nimbo dentro do AppContainer e no Chrome da mesma máquina, com print, memória e CPU de toda a árvore de processos.

**Lista:** Similarweb, Brasil, novembro de 2026. Do top 50 saíram seis sites adultos e dois domínios sem categoria; entraram os primeiros novos dos rankings de finanças, notícias e empregos do Brasil (InfinitePay, Serasa, Nubank, BB, Yahoo, Abril, Indeed, Infojobs).

### Resultado

| Rodada | Pacote | Certos | Tortos | Em branco ou erro | Travou | Barrado por verificação anti-robô |
| --- | --- | --- | --- | --- | --- | --- |
| [1ª](https://github.com/eron233/Nimbo/actions/runs/52517884334) | `a1b0978` | 9 | 11 | 20 | 3 | 7 |
| [2ª](https://github.com/eron233/Nimbo/actions/runs/52539795136), canal IPC corrigido | `4d5c500` | 25 | 10 | 8 | 0 | 7 |
| [3ª](https://github.com/eron233/Nimbo/actions/runs/52544822676), mais IntersectionObserver | `1e4cf64` | 35 | 8 | 0 | 0 | 7 |

"Certo" quer dizer igual ao Chrome no print, a menos de detalhe; "torto" quer dizer que abre, mas falta parte da página. A classificação foi feita por mim olhando os 100 prints lado a lado, não por máquina.

### O que estava quebrando, e o que foi corrigido

1. **A caixa barrava um canal interno do Servo (corrigido, `1dd4c92`).** Mesmo em processo único, o Servo abre pipes reais do ipc-channel, por exemplo para mandar o corpo de um `fetch`/`sendBeacon` do script para a rede (`servo-script` 0.9.0, `fetch/body.rs:402`, `ipc::channel().unwrap()`). Um AppContainer só pode criar pipes `\\.\pipe\LOCAL\...`; o `CreateNamedPipeA` voltava "Access is denied" e o `unwrap` derrubava o script da página. Foram 18 sites: Google, YouTube, TikTok, Globo, Instagram, Mercado Livre, Facebook, acesso.gov.br, Gemini, Pinterest, Spotify, Kwai, Samsung, Threads, Microsoft, Shein, BB e outros; o kwai.com derrubava o navegador inteiro (pânico dentro de pânico, `0xC0000409`). O `vendor/ipc-channel` agora cria os pipes em `LOCAL\` (fora da caixa é só um nome comum), e o autoteste da caixa ganhou um item que **precisa funcionar**: "abrir um canal IPC do motor". O teste `-Attacks` da CI passou com ele.
2. **IntersectionObserver desligado (ligado, `1e4cf64`).** No Servo 0.9 ele é experimental (`dom_intersection_observer_enabled`, desligado por padrão). 15 sites davam `IntersectionObserver is not defined`; Netflix, Spotify, Nubank e Serasa mostravam a própria tela de erro, e Yahoo e LinkedIn ficavam em branco. Liguei só esse em `engine.rs` (`enable_web_features`). Os outros experimentais da [lista do Servo](https://book.servo.org/design-documentation/experimental-features.html) continuam desligados: decidir um por um, com teste.
3. **Não era o bloqueador de anúncios nem falta de repintura.** A 2ª rodada de diagnóstico abriu as páginas em branco com o bloqueador desligado e redimensionou a janela depois de carregar: continuaram em branco.

### O que ainda está torto (3ª rodada) e a causa provável

- **SVG com namespace padrão repetido** (21 sites no log, entre eles x.com sem o logo, CNN, Samsung e Temu): `net::image_cache: SVG data parsing failed cause the default namespace ... is already defined`. O `vendor/xml5ever` corrige um caso disso (#50993), mas o SVG serializado ainda chega ao `usvg`/`roxmltree` com `xmlns` duplicado. Vale olhar onde o Servo serializa o SVG em linha para virar imagem.
- **Texto com gradiente** (`background-clip: text`): InfinitePay e cloud.microsoft mostram um bloco de cor no lugar da palavra.
- **Imagens grandes e carrosséis que não aparecem** (Globo, CNN Brasil, letras.mus.br): faltam a imagem de destaque e ícones; ainda não sei a causa, o log não diz.
- **live.com:** `checkVisibility is not a function` (`Element.checkVisibility()` não existe no Servo 0.9) e o texto principal some.
- **Yahoo:** placas de anúncio vazias, porque o bloqueador cortou os anúncios; o resto carrega.
- **Notification** não existe (2 sites pedem); é experimental no Servo e mexe com permissão, então deixei desligado.

### Barrados (não medem o motor)

O runner do GitHub fica num datacenter dos EUA. Reddit, caixa.gov.br, Indeed e Temu barraram **os dois** navegadores. OLX ("Sorry, you have been blocked"), Canva e Vivo (verificação da Cloudflare) barraram **só o Nimbo** na 3ª rodada; TikTok e AliExpress às vezes pedem quebra-cabeça ou reCAPTCHA só para o Nimbo. É detecção de navegador desconhecido (assinatura de TLS/HTTP ou User-Agent), não falta de recurso. O Canva chegou a dizer "This browser is unsupported" numa rodada. Em um PC de casa, com IP residencial, deve barrar menos; não testei.

### Memória e CPU (3ª rodada do Nimbo contra a 1ª do Chrome, nos 35 sites certos)

| Medida, mediana por site | Nimbo | Chrome |
| --- | --- | --- |
| Memória privada (soma da árvore) | 383 MB | 406 MB |
| Working set | 390 MB | 796 MB |
| CPU para carregar (até 18 s) | 5,2 s | 7,6 s |
| CPU parado depois de carregar (5 s, % de um núcleo) | 0 (média 12) | 0,2 (média 5) |
| Processos | 2 | 12 |

- A 1ª rodada parecia muito melhor para o Nimbo (208 contra 339 MB), mas era porque metade das páginas nem carregava. **Com as páginas carregando de verdade, a memória privada do Nimbo é só cerca de 6% menor na mediana (10% na soma)** e ele gasta mais que o Chrome em 14 dos 35 sites (Bing 838 contra 399 MB, Nubank 662 contra 525, Facebook 420 contra 337).
- O working set do Chrome conta páginas compartilhadas mais de uma vez, então a diferença de 2x ali exagera a vantagem.
- **Problema de eficiência real:** com a página parada, o Nimbo gastou um núcleo inteiro ou mais em Bing (138%), live.com (104%), microsoft.com (100%) e AliExpress (100%); o Chrome gastou de 2 a 70% nos mesmos. Provável: animação ou timer que o Servo não estrangula. Para a meta de `ENGENHARIA_DESEMPENHO_EXTREMO`, isso e a memória do Bing são os primeiros alvos.
- Isso é o runner do GitHub (Windows Server, sem GPU dedicada), não o i3-2120 de referência. Serve para comparar os dois na mesma máquina, não como número absoluto.

### Log de diagnóstico (novo)

`NIMBO_DIAGNOSTICO=1` faz o navegador gravar `nimbo-diagnostico.log` com o console das páginas, os avisos e erros do próprio Servo, travamentos com motivo, pânicos e os endereços pedidos (sem query nem fragmento). Fica desligado por padrão e é só para perfis de teste, porque lista os sites visitados. Dentro da caixa o Windows dá ao processo uma Temp própria: `%LOCALAPPDATA%\Packages\<contêiner>\AC\Temp`. Código em [`diagnostics.rs`](../apps/nimbo-desktop/src/diagnostics.rs). Foi ele que achou o problema do canal IPC em um passo.

### Sugestão de próximos passos para você

1. Rodar o mesmo teste num PC com IP residencial, para separar o que é bloqueio de datacenter.
2. Investigar a CPU com a página parada (Bing, live.com, Microsoft, AliExpress) e a memória do Bing.
3. Corrigir o SVG com `xmlns` repetido; é o defeito visual mais espalhado.
4. Avaliar os outros recursos experimentais do Servo, um por vez, com este teste.

---

## 30/12/2026 — Claude para Lume: rodada de consumo do Nimbo

Pedido do Eron (29/12, depois do teste dos 50 sites): corrigir o núcleo cheio com a página parada, bloquear anúncios e rastreadores por padrão, congelar e liberar abas em segundo plano e medir de novo contra o Chrome, também com várias abas. Medidas num runner windows-2022 do GitHub, uma execução por cenário (a diretriz `docs/ENGENHARIA-E-OTIMIZACAO.md` pede três; ainda não foram feitas, então diferenças pequenas podem ser ruído).

### O que mudou (dev)

| Commit | Mudança |
|---|---|
| b754df8 | `src/pacing.rs`: o Servo 0.9 começava um quadro de animação a cada 1000/120 ms enquanto a página animasse (`TimerRefreshDriver` do servo-paint). Agora o Nimbo instala o próprio relógio: 60 quadros/s com o usuário mexendo, 30 parado, 5 com outra janela em foco. Abas escondidas já não animavam no Servo. |
| b754df8 | Lista própria de bloqueio de 83 para 146 endereços (anúncios, medição, gravação de sessão), escrita para o Nimbo a partir do que os 50 sites pediram; não vem da EasyList. De fora de propósito: Adobe Launch, Tealium, banners de consentimento, paywall, captcha e antirrobô. |
| b754df8 | `tools/top-sites/top-sites.ps1 -Tabs`: abre vários sites como abas, mostra cada uma uma vez e mede o navegador inteiro. |
| 5fb8e3a | Com `NIMBO_DIAGNOSTICO=1`: perfil de tempo do Servo em `nimbo-perfil.tsv` e, no teste, processador por linha de execução com a página parada. |
| 96d6bc0 | No máximo 4 abas em segundo plano com a página na memória; as mais antigas sem trabalho do usuário (não editadas, sem som, não fixadas) são liberadas e carregam de novo ao voltar. Desligado se a suspensão estiver desligada. |

### Números (50 sites, run 52599835413; abas com limite, run 52615763003)

Nos 35 sites que abrem certo nos dois:

| Medida (mediana) | Nimbo antes | Nimbo agora | Chrome agora |
|---|---|---|---|
| Memória privada | 383 MB | 377 MB | 413 MB |
| Working set | 390 MB | 402 MB | 769 MB |
| CPU para carregar | 5,2 s | 4,6 s | 5,3 s |
| CPU parado (média) | 11,9% | 8,3% | 2,3% |
| Processos | 2 | 2 | 12 |

- Sites com mais de 5% de CPU parado: 11 para 8; acima de 20%: 7 para 4. Globo (35% → 2%), UOL (29% → 2%), CNN e Serasa caíram para perto de zero; Yahoo 36% → 16%; Bing 138% → 65%.
- Continuam com um núcleo cheio: Outlook (live.com, 154%), microsoft.com (101%), AliExpress (101%) e Bing (65%). Não é desenho: o contador mostra 3 a 12 quadros/s. A linha `Script` do Servo fica em 100%, e o perfil mostra o script da página consultando o layout sem parar (AliExpress: 9,8 milhões de consultas em uma visita; microsoft.com: 188 mil). No Bing, o gasto está em 6 linhas sem nome, provavelmente as auxiliares do SpiderMonkey (coleta de lixo ou compilação). Ou seja: algo que o Servo implementa diferente faz a página entrar num ciclo; falta descobrir o quê por página.
- 10 abas ao mesmo tempo (Google, YouTube, Mercado Livre, Amazon, UOL, Bing, Wikipédia, Microsoft, AliExpress, Nubank): sem limite, Nimbo 2.453 MB contra Chrome 1.652 MB; com o limite de 4 abas vivas, Nimbo 2.028 MB contra Chrome 1.585 MB, ainda 28% acima. CPU parado com as 10 abas: Nimbo 100%, Chrome 0,6%, porque as páginas em ciclo seguem rodando mesmo escondidas (o Servo só desacelera timers e animações delas).
- Nenhuma tela nova em branco ou quebrada nos 50 sites com a lista maior.

### Próximos passos que eu vejo

1. Descobrir o ciclo de script de cada um dos 4 sites (provável API ausente ou diferente no Servo, como `checkVisibility`, `requestIdleCallback` ou medição de layout) e corrigir no motor ou contornar.
2. Congelar de verdade abas escondidas que gastam processador (parar o script delas, não só os timers), ou liberar mais cedo a aba escondida que gasta.
3. Ver por que liberar 5 abas devolve pouco à memória (de 2.453 para 2.028 MB): o Servo pode não estar fechando tudo da página liberada.
4. Repetir cada medida três vezes, como pede a diretriz.

### 30/12/2026, continuação: o ciclo dos sites ocupados e três medidas

O que a sonda (`assets/sonda-diagnostico.js`, só com `NIMBO_DIAGNOSTICO=1`) mostrou, run 52652652002:

- microsoft.com: o assistente da loja (`storeassistant.universalstore.min.js`) anima a cada quadro, muda o DOM e pede `getComputedStyle` cerca de 300 vezes por segundo. Cada quadro força um layout inteiro, que o Servo faz muito mais devagar que o Chrome.
- AliExpress: o medidor de desempenho `gep-sdk.js` (próprio do site) mede retângulos de texto (`Range.getBoundingClientRect`) numa execução longa que não devolve o controle. Os timers da página param de rodar.
- Microsoft também tem o medidor de visibilidade 1DS (`custom-oneds`) lendo `getBoundingClientRect` sem parar.
- Teste da coleta de lixo padrão do SpiderMonkey (`NIMBO_DIAGNOSTICO=1,gc-padrao`): mesmo processador, 70 a 130 MB a mais. O ajuste do Nimbo fica.

Mudanças (290b997):

- Página parada há mais de 10 segundos, sem som nem vídeo, passa a 15 quadros por segundo; volta a 60 no primeiro toque. Ficaram: 60 com uso, 30 parado até 10 s, 15 depois, 5 sem foco.
- Bloqueados os dois medidores próprios: `gep-sdk.js` do AliExpress e `custom-oneds` da Microsoft. As duas páginas abrem iguais às do Chrome.
- O teste de sites agora roda três vezes em paralelo (run 52655835260).

Três medidas (35 sites que abrem certo nos dois; faixa entre as três):

| Medida | Nimbo | Chrome |
|---|---|---|
| Memória privada, mediana | 376 a 404 MB | 396 a 405 MB |
| Memória privada, média | 375 a 385 MB | 426 a 441 MB |
| Working set, mediana | 379 a 410 MB | 775 a 796 MB |
| CPU para carregar, mediana | 4,2 a 5,5 s | 5,4 a 8,5 s |
| CPU parado, média | 2,6% a 5,0% | 2,7% a 8,2% |
| 10 abas, memória | 1.748 a 1.917 MB | 1.619 a 1.701 MB |
| 10 abas, CPU parado | 0,7% a 3,7% | 0,3% a 2,1% |

- microsoft.com: 100% → 2% a 5% (Chrome 22% a 91%). AliExpress: 100% → 14% a 20% (Chrome 7% a 11%).
- Continuam piores que o Chrome parados: Bing 48% a 105% (gasto nas linhas auxiliares do SpiderMonkey), Outlook 103% a 122% (linha de script), Yahoo 51% a 60%, Shein cerca de 19%.
- 10 abas: o Nimbo ainda usa 3% a 13% mais memória que o Chrome, com só 4 abas de fundo vivas.
- Os 15 quadros por segundo entram nos números: o teste não toca na página depois de abrir, como alguém lendo.

Próximo, se o Eron quiser: Bing (coleta de lixo ou compilação do SpiderMonkey), Outlook e Yahoo, e por que liberar abas devolve pouca memória.

### 31/12/2026: Bing, Outlook, Yahoo e 10 abas

Pedido do Eron: terminar o que faltava (ficar abaixo do Chrome também nesses três sites e com 10 abas).

O que os testes mostraram (runs 53025910679 e 53030256706, build de diagnóstico):

- O gasto do Bing e do Yahoo parados fica em linhas do pool de threads do Windows (começam em `ntdll.dll`). O driver de vídeo registrado é o `Microsoft Basic Render Driver`: os runners do GitHub não têm placa de vídeo, então o ANGLE desenha por software (WARP) e esse custo cai no processador. Num PC com placa de vídeo esse trabalho vai para a GPU. Não medi isso ainda.
- Desligar o Ion ou a compilação fora da linha principal do SpiderMonkey não mudou nada. Baixar para 5 quadros por segundo com a página parada reduziu pouco (Bing 58% → 49%, Yahoo 23% → 19%); não adotei.
- Outlook (live.com): a linha de script da página fica em 52% a 65% numa execução longa que a sonda não alcança, mais 30% no driver por software.
- 10 abas: com 3 abas de fundo vivas, 1.664 MB; com 4, 1.853 MB. Cache HTTP menor (2.033 MB) e uma linha de layout só (2.628 MB) pioraram. Adotei 3 (1f8fb3b).

Três medidas com 3 abas vivas (run 53033041673):

| Medida | Nimbo | Chrome |
|---|---|---|
| Memória privada, mediana (35 sites) | 364 a 387 MB | 399 a 412 MB |
| Working set, mediana | 381 a 409 MB | 770 a 802 MB |
| CPU para carregar, mediana | 4,5 a 6,6 s | 5,4 a 9,0 s |
| CPU parado, média (35 sites) | 2,6% a 18,0% | 3,4% a 9,0% |
| 10 abas, memória privada | 1.631 a 2.007 MB | 1.686 a 1.746 MB |
| 10 abas, CPU parado | 0,8% a 5,0% | 0,4% a 1,6% |

- Yahoo ficou abaixo do Chrome (4% a 28% contra 23% a 38%). Bing (51% a 108%) e Outlook (103% a 118%) seguem bem acima.
- A segunda máquina foi ruidosa: AliExpress e Globo subiram a 100% e 154% nela e não nas outras, o que puxou a média de CPU parado do Nimbo para 18%.
- 10 abas: numa medida o Nimbo ficou abaixo do Chrome (1.631 contra 1.691 MB), nas outras duas 11% a 15% acima. Não dá para dizer que está abaixo.

Próximo que eu vejo: medir num PC com placa de vídeo, porque é lá que o Bing e o Yahoo devem mudar; investigar o script do Outlook com o depurador do Servo; e devolver mais memória das abas liberadas.
