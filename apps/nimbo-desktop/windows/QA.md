# QA de desktop Windows x64

Os testes abaixo exercitam a janela real do Nimbo com o motor Servo e conteúdo
sintético local. Não alteram a trava de navegação pública, não acessam dados reais
do usuário e não constituem homologação de sandbox ou compatibilidade com a web.

## Prova de sessão (CI)

O workflow `desktop.yml` continua executando o smoke básico e o teste
`engine` (renderização, JS, bloqueador e gate com servidor local). Acrescenta:

- `test-qa-metrics.ps1`: valores de controle para memória privada/residente,
  normalização de CPU, reutilização de PID, amostra incompleta e mediana.
- `session-smoke.ps1`: abre três abas locais, exige título gerado por JavaScript
  **e** pixels de cor distinta de cada página. Fecha a terceira, verifica a
  exclusão no arquivo de sessão, reabre pelo teclado, verifica restauração no
  arquivo, fecha o navegador normalmente, relança sem URLs e verifica a seleção
  e os endereços restaurados. Abre uma janela privada com um perfil descartável
  e verifica que ela não criou esse perfil nem alterou a sessão normal.

- `verify-package.ps1`: confere inventário exato, tamanho e SHA-256 da cópia
  portátil. `package-tests.ps1` verifica também recusa a DLL faltante, inventário
  duplicado, caminho relativo, tamanho e conteúdo adulterados.
- `portable-smoke.ps1`: copia os quatro arquivos para um diretório temporário
  com espaços, verifica sua identidade, usa uma pasta de trabalho separada
  e PATH restrito ao Windows; executa a prova de sessão e comprova que as duas
  DLLs ANGLE realmente foram carregadas da cópia portátil. Verifica novamente
  o inventário após a execução.

O artifact `windows-smoke` inclui `portable/run-*/portable-results.json`,
`portable/run-*/session/run-*/session-results.json` e PNGs da
janela própria do teste; sem perfis reais nem captura do desktop inteiro para
esses testes novos. Falha de foco, de pintura, de persistência ou de encerramento
é falha do teste, não pode ser convertida em PASS por inferência.

Execução manual **em máquina/desktop de teste exclusivo**, PowerShell 7 x64:

```powershell
cd apps/nimbo-desktop
cargo +1.95.0 build --release --locked --all-targets --message-format=json-render-diagnostics | Tee-Object -FilePath target/nimbo-build-messages.jsonl
./windows/package.ps1 -BuildMessages target/nimbo-build-messages.jsonl
./windows/test-qa-metrics.ps1
./windows/portable-smoke.ps1 -ExclusiveDesktop
```

Use o binário empacotado pelo workflow quando disponível; não execute em uma
máquina que esteja sendo usada por alguém, nem durante outro teste de GUI. O
harness recusa instâncias Nimbo existentes, verifica a janela em primeiro plano
antes de enviar atalhos e mantém perfis e fixtures em diretórios temporários.
Recomenda-se escala de tela de 100% e sessão gráfica ativa. A ausência de desktop
interativo ou falha de ativação é uma limitação de homologação.

## Comparação Nimbo x Chrome no mesmo Windows

A workflow independente `windows-comparison.yml` executa este mesmo harness em
Windows 2022 hospedado, com Chrome já instalado no runner, sem download ou
substituição. Faz duas rodadas alternadas por contagem de 1, 3 e 10 abas, perfis
novos descartáveis, cinco amostras e intervalos de dois segundos, tudo em
loopback. Não altera a aceitação funcional nem a trava de internet do Nimbo.
Evidência separada inclui hashes, JSON bruto e CSV apenas se calculável.
Se houver amostras inconclusivas, o job sinaliza isso e preserva as evidências;
cada métrica deve ser interpretada apenas para pares elegíveis. Não é teste no
hardware i3-2120, em sites públicos, nem uma promessa de consumo menor.


`compare-chrome.ps1` não roda na CI por padrão: o hardware do runner não é a
máquina de referência. Execute no hardware Windows que deseja medir, com
desktop exclusivo, sem aplicações concorrentes e com ambos os navegadores
fechados (o harness **não encerra** instâncias abertas previamente):

```powershell
./windows/compare-chrome.ps1 -ExclusiveDesktop -ChromeExe 'C:\Program Files\Google\Chrome\Application\chrome.exe'
```

Para uma primeira checagem mais curta, use `-TabCounts 1,3 -Rounds 1 -Samples 3 -ProfileModes fresh`.
A configuração padrão realiza 1, 5 e 10 abas, três rodadas, ordem alternada
Nimbo/Chrome, cinco amostras de processo por rodada, duas fases (`fresh` e
`reused`) e intervalo padrão de três segundos entre execuções. Para cada contagem os dois
processos recebem os mesmos bytes HTML (DOM/CSS/JS inline, hashes no JSON)
por HTTP em um servidor sintético em 127.0.0.1 com porta dinâmica; o HTML
versionado da carga mantém o mesmo hash entre invocações (rotas aleatórias
isolam cada execução),
perfis sintéticos novos na fase `fresh`, reaproveitados após fechamento limpo
na fase `reused`, e a mesma dimensão externa de janela (a área interna pode variar pelo
chrome visual de cada navegador). O Nimbo desabilita a
restauração de sessão **somente nesses perfis QA** nas duas fases para que a
lista de URLs da linha de comando não duplique abas. Chrome inicia com perfil
sintético e flags registradas; não são usados perfis reais. A ordem dos
navegadores é invertida entre fases e alternada entre rodadas. Cada aba é efetivamente ativada e
verificada pelo título após JS e cor na tela, evitando comparar dez abas
visíveis de um navegador com dez abas apenas registradas e nunca carregadas do
outro. Depois da visita, mede-se a política padrão de memória de cada navegador
(abas previamente visitadas podem congelar ou ser descartadas).

O resultado em `target/compare-windows/run-*/comparison.json` preserva hashes
dos binários, versão do Chrome, dados de hardware quando disponíveis, flags,
dimensões, tempos de visita e amostras da árvore de processos com PID, hora de
criação, RAM e CPU. `summary.csv` agrega medianas de pares por contagem e fase, mesma dimensão e
uma execução aprovada de cada navegador. Os números de pares elegíveis são
separados por RAM, CPU, startup e tempo de visita; churn invalida o delta CPU
mas não uma fotografia completa de RAM ou visita GUI já comprovada. O JSON
bruto registra as amostras, overhead da coleta e RAM física disponível antes
de cada execução. Não se divide RAM
por número de abas nem se compara PSS do Linux.

- Private bytes: soma do comprometimento privado; não é RAM física exclusiva.
- Working set: soma do residente, pode contar páginas compartilhadas mais de
  uma vez.
- CPU: delta de tempo de CPU da árvore dividido pelo intervalo real de parede e
  quantidade de CPUs lógicas, em percentagem da capacidade lógica do host.
  Também há CPU equivalente por núcleo. Usa ponto médio da coleta de cada
  árvore para o intervalo; overhead médio acima de 20% do intervalo invalida
  o delta. Processos breves que nascem e morrem entre coletas podem escapar.
- Startup: a primeira pintura sem resize permanece diagnóstica. A medida
  controlada inclui resize, ativação e polling; só entra no resumo se os dois
  navegadores exibirem a mesma aba inicial. A fotografia nesse momento registra
  RAM privada/residente da árvore viva (não pico), e soma CPU acumulada dos
  processos vivos observados (limite inferior, exclui processos já encerrados
  ou não descobertos). Não é CPU total exata de startup.
- Tempo da sequência: mesmos atalhos/ordem de visita, incluindo overhead de
  automação. A soma de tempos de visita exclui salvamento de screenshots e
  permanece separada do tempo total de parede da sequência. Não é latência
  interna pura do motor.
- Cada rota HTTP de fixture é registrada em memória, não é um caminho de disco.
  Respostas usam Cache-Control:no-store; o JSON registra a contagem GET por
  rota/execução e exige que cada aba tenha sido obtida do servidor.
- Perfil Chrome sintético com flags registradas para pular a primeira
  execução, não sincronizar e limitar rede própria em segundo plano. O cache
  do sistema fica intacto; `fresh`/`reused` significam estado do perfil, **não**
  cache de SO frio/quente. As respostas HTTP continuam no-store e exigem novo
  GET em ambas as fases. Não significa ausência total de atividade externa do
  Chrome.
- Sem sites reais, rede, energia, GPU/VRAM ou WPT. A carga sintética é apenas um
  primeiro recorte comparável; não extrapolar economia de RAM/CPU para Chrome
  de uso cotidiano nem declarar desempenho no i3-2120 sem executar ali.

**Estado de evidência (26/12/2026):** [comparação hospedada `66773a1`](https://github.com/eron233/Nimbo/actions/runs/51906500378), [artifact JSON/CSV](https://github.com/eron233/Nimbo/actions/runs/51906500378/artifacts/17896478155). Windows Server 2022 build 20348, Xeon Platinum 8573C (2 núcleos/4 lógicos), ~16 GiB, vídeo Hyper-V, Chrome 159.0.8154.59. Todas as 12 execuções fizeram as visitas por título/pixels e cada URL recebeu um GET; estado final `inconclusive-samples` porque nem todas as métricas tiveram dois pares válidos.

| Abas | Pares memória | Privado Nimbo/Chrome (MiB) | Residente somado Nimbo/Chrome (MiB) | Pares CPU | CPU ociosa Nimbo/Chrome (% do host) | Tempo visita Nimbo/Chrome (ms), 2 pares |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | 104.04 / 240.07 | 120.71 / 515.37 | 1 | 0 / 0.1938 | 314.5 / 111.0 |
| 3 | 2 | 153.65 / 310.89 | 225.82 / 653.92 | 2 | 0 / 0.0966 | 447.8 / 374.0 |
| 10 | 2 | 298.33 / 499.48 | 562.66 / 1091.25 | 1 | 0 / 0 | 1753.7 / 1367.4 |

Primeira pintura controlada com 1 aba: 1626.9 / 4463.7 ms (2 pares); com 3 ou 10, primeira aba diferente em ambos, logo sem comparação de startup. CPU zero significa nenhuma variação nos intervalos observados, não ausência universal de custo. A soma residente conta compartilhamento repetido; a memória privada é comprometida, não RAM física exclusiva. Os resultados são apenas do runner e da carga sintética local, não comparação real em sites públicos nem medição no i3-2120. Navegação pública continua bloqueada. A [CI funcional `683fdf3`](https://github.com/eron233/Nimbo/actions/runs/51903474304) aprovou 101 testes e 10 categorias; a seguinte `66773a1` aprovou 9/10, Salvar interrompido antes do GET por mudança de HWND. A [CI `6bce9f8`](https://github.com/eron233/Nimbo/actions/runs/51909700034) voltou às dez categorias aprovadas. Não considerar o laboratório homologação de distribuição.

A verificação SHA-256 confirma integridade em relação ao manifesto fornecido;
não autentica autoria, não comprova assinatura de código nem substitui
auditoria de segurança. Esta prova portátil roda apenas no ambiente de QA,
sem instalar nada, sem publicar executável e sem alterar PATH do usuário.

## Download de anexo: consentimento nativo e resposta original

Em desktop Windows x64 **exclusivo de teste**, após empacotar o binário:

```powershell
./windows/download-dialog-smoke.ps1 -ExclusiveDesktop
```

O script inicia seu próprio servidor HTTP em `127.0.0.1` com porta dinâmica
e quatro respostas artificiais `Content-Disposition: attachment`. Cada caso
abre o Nimbo empacotado com um perfil temporário independente. O painel deve
mostrar a origem da resposta e o botão de consentimento identificáveis por
UI Automation. O teste não envia entrada a janelas de outros processos,
não usa dados reais, nem contata sites públicos.

- **Salvar:** aciona o diálogo nativo pertencente à janela Nimbo, escolhe
  um caminho novo dentro da pasta artificial, valida SHA-256 dos bytes
  recebidos e `Zone.Identifier` (zona 3).
- **Cancelar:** abre o diálogo nativo e o cancela; não deve publicar arquivo
  nem deixar estágio temporário.
- **Arquivo existente:** tenta consentir para um sentinela já existente;
  o navegador deve rejeitar sem alterar seu hash. Um diálogo de substituição
  inesperado falha de forma segura (o script não confirma sobrescrita).
- **Recusar:** rejeita a oferta diretamente no painel sem abrir o seletor.

Cada caso exige exatamente uma requisição HTTP de anexo. A evidência de
sucesso fica em `target/smoke/download-dialog/run-*/download-dialog-results.json`
e registra hash do executável, contagens e hashes sintéticos, sem caminhos
ou conteúdos pessoais. O teste não substitui o teste de motor
`download_contract` (truncamento, limite e cancelamento ativo), nem comprova
isolamento de processos, proteção integral do destino por handle/volume,
downloads de páginas públicas ou homologação em hardware físico.

**Evidência atual (28/12/2026):** os quatro casos passam na CI Windows
(etapa `download_dialog`), e também dentro do AppContainer com `-Sandboxed`
(seção abaixo).

## Navegador dentro do AppContainer (28/12/2026)

As outras etapas rodam com `NIMBO_SEM_ISOLAMENTO=1` (laboratório sem caixa).
Estas rodam o pacote como o usuário o abriria, dentro da caixa:

- `sandbox-smoke.ps1 -Attacks`: `nimbo.exe --testar-isolamento` inicia um
  processo exatamente como o navegador e tenta ler e gravar arquivo do
  usuário, abrir o intermediário, loopback, rede local, iniciar programa e
  ler o ambiente (tudo negado) e alcançar a internet (precisa funcionar).
- `sandbox-smoke.ps1 -PublicSite`: abre `https://example.com`, exige o título
  numa janela do processo isolado e que ele morra junto com o intermediário.
- `sandbox-smoke.ps1 -CloseNormally`: fecha a janela como o usuário; o
  navegador e o intermediário precisam sair, o intermediário com código 0
  (ele devolve o código do navegador, que não é legível de fora da caixa).
- `download-dialog-smoke.ps1 -Sandboxed` e `import-dialog-smoke.ps1 -Sandboxed`:
  os mesmos casos das seções de download e importação. A janela e os
  controles são conferidos contra o processo isolado, as janelas de salvar e
  abrir contra o intermediário (`qa-sandbox.ps1`). O servidor de download é
  loopback, então o teste isenta de loopback só o contêiner do perfil de cada
  caso (`CheckNetIsolation LoopbackExempt`) e remove a isenção ao final.
  Isso roda só no runner descartável, nunca no PC de alguém.

Se a caixa não puder ser preparada, o Nimbo abre no laboratório e avisa.
Salvar e remover senha no cofre e exportar não têm teste de interface dentro
da caixa; a migração do cofre para fora do perfil tem teste unitário.

## Fixtures HTTP para a GUI

A navegação `file:` está bloqueada pelo gate e pelo Servo, inclusive arquivos
locais. O smoke de janela, sessão/restauração, pacote portátil e comparação
com Chrome usam agora `qa-http-fixture.ps1`, um servidor in-memory restrito
ao endereço numérico `127.0.0.1`, em porta dinâmica, sem DNS e sem diretório
de arquivos servido. Apenas rotas HTML explicitamente registradas existem.
O mesmo servidor fica ativo enquanto o teste de sessão fecha e reabre o
navegador; a restauração deve recuperar os mesmos URLs e receber novamente
as páginas. O benchmark mantém o mesmo servidor e os mesmos bytes para os
dois navegadores em cada contagem de abas, e registra os GETs por execução.

Execute a prova independente do fixture com:

```powershell
./windows/test-qa-http-fixture.ps1
```

Ela verifica hashes exatos, contagens GET, resposta HEAD, no-store, rejeição
de rotas desconhecidas/traversal/duplicadas e fechamento do listener mesmo
com cliente ocioso. Não abre nenhum navegador e não depende de rede externa.
O servidor de downloads continua sendo seu fixture separado, restrito a
loopback; os URLs `file:` em testes de rejeição de importação/gate permanecem
de propósito. Nenhum gate foi relaxado.

**Estado de evidência:** prova do fixture e sintaxe PowerShell verificadas
isoladamente; a execução das interfaces reais continua dependente da CI
Windows x64 com desktop interativo.

## Cobertura de compatibilidade do motor

A próxima rodada do teste `cargo test --release --locked --test engine`
inclui um fixture HTTP sintético separado, limitado a `127.0.0.1` sem
document-root, para validar Fetch/JSON, CORS entre duas origens loopback,
execução de um módulo WebAssembly mínimo e submissão real de formulário POST.
O servidor e seus limites foram conferidos isoladamente; cada resultado do
motor será atribuído à execução Windows correspondente, não presumido.

O próximo nível de homologação, após estabilizar a interface e manter o gate
de produção fechado, é fixar a revisão do [Web Platform Tests](https://web-platform-tests.org/running-tests/from-local-system.html)
e a revisão do Servo, rodando a infraestrutura em Windows x64. O Nimbo não é
o servoshell: precisa de adaptador de teste para seus WebViews reais (por
exemplo, interface WebDriver ou runner Rust disponível apenas em builds de QA).
Não publicar DevTools/controle remoto de teste na distribuição. Resoluções,
portas e certificados de teste devem estar restritos ao servidor descartável
local; não modificar DNS, certificados ou hosts da máquina do usuário nem
abrir o gate público para rodar WPT. Começar com DOM, HTML/forms, CSS,
Promise/Fetch/CORS, cache/storage e ampliar para reftests/testdriver. Relatar
PASS/FAIL/TIMEOUT/CRASH/SKIP e o SHA exato; comparar com outro navegador no
mesmo ambiente quando útil. Resultado upstream em wpt.fyi não é resultado
do Nimbo. Referências: [testes Servo](https://book.servo.org/contributing/testing.html),
[Servodriver](https://book.servo.org/design-documentation/servodriver.html).

Sites públicos e fluxos com login só entram na homologação depois de
confirmar o isolamento e a mediação dos recursos de runtime, usando contas
sintéticas autorizadas para autenticação. Não importar tokens ou cookies
de outros navegadores.


## TLS do motor (fixture descartável)

O modo `cargo test --release --locked --test engine -- --tls-contract`
roda um processo Servo separado com uma CA exclusiva da prova, **sem instalar
uma raiz de confiança no Windows**, sem ignorar erros de certificado e sem
liberar internet. O servidor aceita apenas loopback. O teste exige uma
página HTTPS real renderizada com o IP certificado e uma segunda conexão real
recusada quando o hostname não corresponde ao certificado, antes de HTTP.
As chaves são exclusivamente sintéticas; a chave privada da CA não está
no repositório. Fixture validado isoladamente com Rustls e OpenSSL; a
execução integrada no Windows ainda precisa passar.

A etapa de armazenamento de cache da CI vem após a homologação para que
resultados de compilação e testes apareçam antes do upload grande.
O cache usa uma chave estável por toolchain e manifests/lock. Alterações
somente de código não provocam novo upload de vários GB; o Cargo continua
recompilando as fontes modificadas. A primeira execução com a nova chave
pode salvar cache novamente, depois dos resultados.

### Diagnóstico da inicialização privada

A [revisão `2ee5d09`](https://github.com/eron233/Nimbo/actions/runs/51912858372) aprovou 103 testes Rust e 10/10 categorias. A [rodada `d3ec3fb`](https://github.com/eron233/Nimbo/actions/runs/51916129073) repetiu os 103 testes e aprovou 9/10 categorias. A e B confirmaram identidade independente no mesmo origin, recusa de duplicata e persistência após encerramento e relançamento; a primeira janela privada não satisfez a espera por título e pixels (título vazio no final), e o encerramento normal também não foi observado. O [artifact](https://github.com/eron233/Nimbo/actions/runs/51916129073/artifacts/17899858346) não registrou a requisição dessa janela nem o inventário de suas janelas. Não é evidência de vazamento entre perfis nem de uma causa específica. A nova coleta de falha registra o nome da etapa, contagem de GETs da fixture, identidade do processo, presença de janela principal, presença de título esperado, metadados das janelas próprias (inclusive invisíveis), eventual alerta nativo de startup e tamanho da árvore; não repete a navegação nem reduz a exigência de título, pixels, GET, isolamento ou encerramento. A validação Windows da coleta permanece pendente.

Separadamente, a revisão do código vendorizado identificou que o modo temporário do Servo podia obter um caminho de cache HTTP em disco fora do diretório temporário de vida curta. O Nimbo usa esse modo para janelas privadas; o cache em memória continua disponível. A política agora retorna ausência de cache em disco para qualquer engine temporário, inclusive se um caminho for configurado, mantendo a regra anterior para engine persistente. Dois testes unitários cobrem ambas as combinações; a regressão falhou com a seleção anterior e passou após a alteração. A prova do Windows cria uma raiz TEMP/TMP exclusivamente sintética para ambos os lançamentos privados e exige ausência de arquivos do cache HTTP enquanto cada janela está ativa e após seu encerramento. Não inspeciona conteúdo de cache, TEMP do usuário nem arquivos privados reais. A prova nativa ainda não foi executada nesta revisão e a causa do timeout anterior permanece desconhecida.

**Resultado da revisão `1903e4b` (26/12, 05h30 BRT):** a [CI desktop](https://github.com/eron233/Nimbo/actions/runs/51919240847) aprovou 105 testes Rust e 10/10 categorias, inclusive os dois lançamentos privados e três verificações de ausência de arquivos do cache HTTP na raiz sintética. O [artifact verificado](https://github.com/eron233/Nimbo/actions/runs/51919240847/artifacts/17900448665) tem SHA-256 `b4289a8dd6edbdada75603ce8a3b336ded7d18343fa80b86d89c56742b5c3561`, 1.130.601 bytes; o JSON de perfis confirma um GET por fixture privada, estado esperado e zero arquivos nos três pontos. O encerramento foi aceito; nenhum perfil privado declarado foi criado. O [laboratório de isolamento](https://github.com/eron233/Nimbo/actions/runs/51919240759) aprovou 19 testes. A falha de inicialização privada da rodada anterior não foi reproduzida; a causa permanece não comprovada. A correção de seleção do cache é independente. A medição de 93 MiB privados e 2 processos é do runner hospedado, não do hardware de referência.
