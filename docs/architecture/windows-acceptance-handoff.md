# Homologação prática do Nimbo — Codex / Skydive

Escopo: Windows x64, branch `dev`. Este roteiro não autoriza distribuição nem habilita navegação pública. Registrar o SHA exato do checkout e trabalhar sem criar branches extras.

## 1. Evidências existentes

- [HTTPS fixo](https://github.com/eron233/Nimbo/actions/runs/50852866497): HTTP 200, 577 bytes, sem renderização.
- [Pipeline de renderização separado](https://github.com/eron233/Nimbo/actions/runs/50860435760): aprovado em Windows/Linux com conteúdo sintético.
- [Janela nativa](https://github.com/eron233/Nimbo/actions/runs/50860824773): aprovada com pixels do subprocesso.
- [Transferência gráfica GDI](https://github.com/eron233/Nimbo/actions/runs/50861072433): aprovada.
- [AppContainer / auditoria WFP](https://github.com/eron233/Nimbo/actions/runs/50859224295): token e negação de arquivo comprovados; TCP inconclusivo, mesmo com auditoria de falha habilitada na VM descartável.
- [Renderer AppContainer](https://github.com/eron233/Nimbo/actions/runs/50861469953/job/156984152504). A fixture embutida passou. A etapa de restrições do AppContainer falhou. O IPC sob AppContainer e o isolamento TCP ainda exigem validação.

## 2. Preparação e teste prático

Usar checkout limpo e ferramentas MSVC x64 com Rust 1.85.1 instalado. Executar no desktop Windows interativo, como usuário normal, sem perfis, credenciais ou dados reais. Não alterar firewall, exceções de loopback, políticas de segurança ou permissões globais.

Na raiz, execute primeiro `cargo +1.85.1 fetch --locked` para preparar o cache. A validação usa esse cache em modo offline.

```powershell
.\tools\test_windows_lab.ps1
.\target\release\nimbo-desktop.exe
```

Para confirmar exclusivamente o diagnóstico HTTPS fixo, executar explicitamente:

```powershell
.\tools\test_windows_lab.ps1 -IncludeHttps
```

Registrar saída, códigos de retorno, SHA dos binários e versão do Windows. Abrir a janela e verificar: abas, Ctrl+T, Ctrl+W, Ctrl+Shift+T, Ctrl+Tab, histórico, favoritos, digitação da barra, redimensionamento, escala de DPI, fechamento e reinício. Navegação para `nimbo://documents` deve funcionar. URL externa ainda deve ser rejeitada sem alterar a navegação confirmada. Registrar capturas sem informações pessoais.

## 3. Critérios de conclusão ainda abertos (implementação, não somente teste)

1. Ampliar o transporte isolado para além da fixture fixa após validar os gates de segurança. O smoke local já percorre o transporte sintético, o renderer em AppContainer e a janela Win32.
2. Validar isolamento de rede no processo real. A fixture de IPC já comprova que o worker pode usar o handle concedido enquanto o acesso ao mesmo arquivo pelo caminho é negado. O worker verifica os limites atuais do Job Object ao iniciar. Timeout sozinho continua insuficiente como prova de isolamento TCP.
3. Implementar navegação externa mediada pelo serviço de rede, URL/origem, resposta, cancelamento e erros, com validação de certificado e sem credenciais ou redirecionamentos automáticos durante a primeira etapa. Não utilizar o parser de fixtures como mecanismo de segurança.
4. Validar o motor HTML/CSS para conteúdo público. A fixture de transporte já usa a árvore HTML5 do html5ever. A projeção DOM, a cascata CSS e o layout continuam limitados. Scripts e recursos externos continuam desabilitados.
5. Depois dos gates anteriores, validar primeira página HTTPS estática sob isolamento, em ambiente descartável, e só então ampliar a compatibilidade e o conjunto de sites.
6. Homologar desempenho, acessibilidade e compatibilidade no hardware de referência antes de alegar prontidão de produto.

O agente de homologação deve registrar PASS / FAIL / BLOQUEADO por item, acompanhado de evidência. Não converter ausência de evidência em aprovação. Não abrir conteúdo arbitrário com o renderer experimental fora do sandbox. Nenhuma alteração de segurança está autorizada para fazer um teste passar.

## 4. Entrega

Atualizar README com evidência por SHA e abrir registro de regressões. A aprovação do script local é aprovação do laboratório, não do navegador público. O navegador completo, o instalador e os testes em equipamento físico permanecem pendentes.

## 5. Resultado local em 21/12/2026

Windows x64 build 19045, Rust 1.85.1 MSVC. Base
`556f4c0362cef8179fa435e6c1a77c43ae0525dd` com a correção local em
`nimbo_desktop_local_page/mod.rs`.

| Verificação | Resultado |
| --- | --- |
| Testes do workspace e build release | PASS. 121 testes, incluindo a regressão de HTTP local. |
| Smoke Win32 | PASS. Inclui projeção DOM, restauração da última aba, favoritos e histórico. |
| HTTP local via janela | PASS. Antes da correção, o smoke retornava Winsock 10035. A correção limita a espera por accept e aplica timeouts de I/O ao socket aceito em modo bloqueante. |
| Transporte sintético com renderizador separado e apresentação GDI | PASS. Pixels recebidos pelo processo da janela e verificados no DIB. |
| Diagnóstico WinHTTP fixo | PASS. HTTP 200, 577 bytes recebidos sem renderização. |
| Atalhos físicos, DPI, isolamento TCP e navegação pública | Pendentes. O smoke exercita comandos da janela e fixtures sintéticas. |

Hashes SHA-256 do build local:

- `nimbo-desktop.exe` `452629EC56480AB130753AB9E62DBB2FE48F4B2BDF044E6DA4A47CA227EA21E3`
- `nimbo-network-probe.exe` `F75FC72E19EE4B9D9EA1DC01C3773AC0C204E1DDCDD052F9E684ECDB8222F03B`
- `nimbo-render-worker.exe` `CEAE0EB14B59D9A359F36017B7546F5CE926266C7DDDD0B474E7F1617E307BDA`

## 6. IPC do renderizador em AppContainer

Teste local no mesmo Windows x64 build 19045. O comando abaixo usa a biblioteca
do workspace e compila somente o probe de sandbox, sem instalar o runtime Boa.

```powershell
cargo +1.85.1 build --release --locked --offline --lib --bins
rustc +1.85.1 --edition 2021 -L dependency=target/release/deps --extern nimbo_core=target/release/libnimbo_core.rlib experiments/js/src/bin/nimbo-sandbox-probe.rs -o target/release/nimbo-sandbox-probe.exe
.\target\release\nimbo-sandbox-probe.exe --renderer-positive
.\target\release\nimbo-desktop.exe --smoke --isolated-transport-fixture-smoke
```

- **PASS** em três execuções. O worker comprovou o SID esperado de um
  AppContainer sem capabilities, aceitou a fixture sintética de tamanho fixo
  pela entrada padrão e retornou um frame de pixels validado no processo pai.
- **PASS** nos controles negativos. Um SID diferente e uma fixture truncada
  retornaram erro e zero bytes na saída de pixels.
- **PASS** com pipes anônimos para pixels e diagnósticos. O broker consome as
  saídas durante a execução e limita o frame a 65.548 bytes e os diagnósticos
  a 512 bytes. Excesso, erro de leitura ou prazo de 10 segundos aciona o
  encerramento do worker. Os controles de pipe verificam a rejeição de um byte
  além do limite e a entrega dos bytes finais após o fechamento do escritor.
- **INCONCLUSIVO** no probe de restrições. A leitura e a escrita do arquivo
  privado foram negadas, mas a conexão TCP expirada com controles positivos do
  listener não demonstra a causa da negação.
- **PASS** em três execuções consecutivas do fluxo Win32 isolado. O processo de transporte gerou a fixture.
  O broker validou o frame, criou um AppContainer sem capabilities e entregou
  ao worker somente os handles de entrada, saída e diagnóstico. O smoke
  comprovou os pixels retornados no DIB usando GDI. O executável do broker
  deve estar ao lado do desktop. O controle sem o broker, com o worker offline presente, encerrou o modo
  isolado com erro. O smoke anterior permanece disponível para a fixture sem AppContainer.

## 7. Parser HTML5 no renderizador

O renderizador usa html5ever 0.35.0 via scraper 0.24.0 com features padrão
desabilitadas. A fixture passou a usar um atributo sem aspas e a omitir
fechamentos, mantendo a mesma projeção visível. Os testes verificam elementos
implícitos, entidades, tratamento inerte de subárvores ativas e limites de
entrada, nós, profundidade e atributos. A projeção conserva somente os
atributos id e class utilizados pelo laboratório.

No Windows x64 com Rust 1.85.1, passaram 124 testes do workspace, o build release, a prova de IPC no AppContainer e o smoke do transporte até o DIB Win32 com a nova fixture.

A triagem de arquivos publicados conferiu checksums e declarações de licença
em 55 pacotes no lockfile raiz e 170 no lockfile do laboratório JS. No lockfile
raiz, a triagem não encontrou arquivo de aviso reconhecido em fxhash 0.2.1,
mac 0.1.1, match_token 0.35.0 e selectors 0.31.0. O inventário final de avisos
da distribuição segue pendente.

## 8. Folhas de estilo na fixture de transporte

O renderizador carrega blocos CSS do head processado pelo html5ever. A fixture
contém duas folhas com regras concorrentes. O texto vermelho confirma que o
seletor de ID prevalece sobre o seletor de tag mais recente. O fundo ciano
confirma que, com a mesma especificidade, prevalece a última declaração. O
smoke Win32 amostra ambas as cores no DIB recebido do renderizador.

As folhas selecionadas compartilham os limites de tamanho e número de regras.
Blocos separados são analisados separadamente. O modo aceita folhas para tela
e ignora folhas de impressão. CSS externo e regras condicionais ainda estão fora desse caminho.

## 9. Validação da resposta HTTPS fixa

O diagnóstico WinHTTP do laboratório aceita HTTP 200 completo, Content-Type
text/html, charset UTF-8 quando declarado, codificação identity e corpo UTF-8
não vazio de até 64 KiB. Quando Content-Length está presente, a leitura tem
de corresponder ao valor declarado. O probe rejeita Content-Range, cabeçalhos
repetidos entre os metadados verificados e valores acima da capacidade local
de leitura. O corpo fica somente na memória do diagnóstico e a saída é um
resumo de status e tamanho. Cookies, redirecionamentos e autenticação
continuam desabilitados.

Windows x64, Rust 1.85.1. Passaram 128 testes do workspace, incluindo o teste
WinHTTP em loopback que distingue um cabeçalho ausente, único, duplicado e
grande demais. A homologação HTTPS de example.com retornou 200 e 577 bytes.
O teste de cabeçalhos utiliza uma resposta HTTP sintética em loopback. O
diagnóstico real verifica TLS pelo WinHTTP. O gate de isolamento TCP do
renderizador segue aberto.

## 10. Fronteira de arquivo no worker real

O broker controla a leitura e a escrita do arquivo temporário da fixture e
passa ao AppContainer apenas o handle de leitura para a entrada. O worker
comprova o SID e os limites do job, tenta abrir o mesmo arquivo pelo caminho
para leitura e para escrita e exige PermissionDenied em ambas. O renderizador
usa então o handle recebido para consumir a fixture, sem alterar permissões.

O probe positivo e o smoke isolado Win32 passaram no Windows x64. A CI exige
o marcador específico de negação de abertura pelo caminho. O ensaio é
limitado ao arquivo sintético de IPC e não prova isolamento de TCP.

## 11. TCP no renderizador real

O modo de diagnóstico do worker exige o SID exato de um AppContainer sem
capabilities, confirma o Job Object e aceita somente os endereços numéricos
127.0.0.1 e ::1 com porta não nula. Esse modo não interpreta HTML. O broker
executa um controle positivo antes e outro depois, com o mesmo listener
aberto. Uma conexão do renderizador recebida pelo listener falha o teste.

Depois de preparar os binários como na seção de IPC:

```powershell
.\target\release\nimbo-sandbox-probe.exe --renderer-network-v4
.\target\release\nimbo-sandbox-probe.exe --renderer-network-v6
```

No Windows 10 x64 build 19045, ambos os probes confirmaram a identidade e
os controles do listener, sem aceitar conexão do renderizador. Ambos
retornaram timeout e permanecem inconclusivos. O teste fora do AppContainer
rejeitou a execução do modo de diagnóstico. Para IPv4 e IPv6, a auditoria na
VM descartável de CI correlaciona o evento WFP 5157 pela janela de execução,
pelos endereços de loopback e pela porta de destino. Um evento de saída usa o
PID do renderizador. Um evento de entrada usa o PID do listener e exige a
origem de filtro AppContainer Loopback. A
[documentação da Microsoft sobre a origem dos filtros](https://learn.microsoft.com/windows/security/operating-system-security/network-security/windows-firewall/filter-origin-documentation)
descreve esse campo no Windows 11 e no Windows Server 2022 em diante.

Os probes locais emitiram os dois PIDs e a porta para ambas as famílias.
O seletor aceitou eventos de saída e entrada simulados e rejeitou origem,
PID, porta, endereço e horários divergentes. A conta local não tem o
privilégio exigido para consultar a política de auditoria. A evidência de
um evento real para a tentativa do renderizador ainda depende da execução
em uma VM descartável com acesso ao log de segurança.

## 12. Recuperação de CSS nas folhas da página

A fixture do renderizador usa o cssparser 0.35.0, já presente no lockfile,
para interpretar regras e declarações de folhas do documento. O modo de
página ignora declarações inválidas ou desconhecidas, seletores ainda
incompatíveis e at-rules, incluindo @import. Suporta comentários, listas de
seletores simples e !important. Na cascata, aplica a importância, a maior
especificidade entre os seletores correspondentes e a ordem da fonte.

O parser de folhas estritas usado pelas fixtures legadas continua rejeitando
CSS fora do subconjunto. As folhas do modo de página mantêm os limites
cumulativos de bytes e tentativas de regra, além do limite de declarações por
regra. Os estilos externos seguem fora do pipeline.

## 13. Estilo inline na cascata

O caminho de página interpreta atributos style com a mesma recuperação de
declarações das folhas da página. Os atributos e folhas compartilham o teto
de bytes de CSS, e cada atributo está sujeito ao limite de declarações. A
projeção guarda somente declarações já interpretadas associadas ao nó.
As declarações inline vencem seletores de folha na mesma importância. As
declarações !important da folha prevalecem sobre declarações inline normais.

A fixture usa padding inline de 2 pixels sobre uma declaração de folha
com padding zero. O smoke verifica o deslocamento do primeiro glifo
vermelho e amostra suas cores no DIB Win32 com o renderizador isolado.

## 14. Seletores estruturais

As folhas da página usam a biblioteca selectors 0.31.0 do Servo para
encontrar correspondências na árvore HTML5 antes de projetar o DOM de
renderização. O subconjunto aceita seletores de tipo, ID, classe e
atributo, seletores compostos, combinadores de filho e descendente e listas.
A regra usa a especificidade do seletor correspondente mais específico.
Os atributos usados para casar seletores não precisam ser copiados ao DOM
de renderização.

As listas, os componentes e os combinadores de descendente têm limites.
Pseudoclasses, pseudoelementos e combinadores de irmãos ficam fora do
subconjunto atual. A fixture estiliza main > p.note[data-lab] e mantém
padding inline. A cor do glifo e o deslocamento são verificados até o DIB.

## 15. Fluxo inline

O layout reúne texto de elementos inline, como em, strong e a, na mesma
linha. Espaços ASCII adjacentes colapsam entre os nós. Uma palavra
fragmentada por marcação é medida antes da quebra. A altura da linha
acompanha o maior glifo, e br encerra a linha atual sem inserir uma
linha vazia adicional. O modo atual mantém alinhamento pelo topo e
glifos bitmap, com quebra de emergência para palavras largas.

O CSS aceita display inline, block e none. O subconjunto inline aplica
cor e escala de fonte. Caixas e decoração inline completas continuam
pendentes. A fixture usa uma palavra verde marcada com em entre trechos
vermelhos. O smoke Win32 compara o posicionamento na mesma linha e as
cores no DIB vindo do renderizador isolado.

## 16. Glifos vetoriais Unicode na fixture isolada

O worker carrega Noto Sans Regular a partir de bytes embutidos e usa
fontdue 0.9.3 para métricas e máscaras antialias. O mesmo avanço em pixels
informa a quebra de linha e a rasterização usa a posição da linha de base
da fonte. O cache de máscaras dura um frame e guarda no máximo 256 glifos.
Os documentos locais legados mantêm a fonte bitmap. O worker não lê fontes
do sistema nem carrega fontes externas.

A fixture contém a palavra acentuada transmissão. O teste de IPC compara
os pixels da página com os pixels de uma referência sem o til. O ensaio
Win32 confere no DIB o texto verde ao lado do vermelho na mesma linha.
A cobertura da fonte é limitada, e shaping, kerning e bidi continuam
pendentes.

A fonte original foi obtida da revisão
[ffebf8c1ee449e544955a7e813c54f9b73848eac](https://github.com/notofonts/noto-fonts/tree/ffebf8c1ee449e544955a7e813c54f9b73848eac).
A licença original acompanha o arquivo em
[OFL.txt](../../crates/nimbo-core/assets/noto-sans/OFL.txt).

- NotoSans-Regular.ttf SHA-256 `B85C38ECEA8A7CFB39C24E395A4007474FA5A4FC864F6EE33309EB4948D232D5`
- OFL.txt SHA-256 `0DAB92D0544F7B233403F14B84A663BDBFA746982EDA629E7F4F9FFE1B036FEB`

No build release local x64, o desktop ocupou 465.408 bytes e o worker
1.909.760 bytes. A nova triagem conferiu 57 pacotes no lockfile raiz e 172
no lockfile do laboratório JS. Esses tamanhos são de arquivos executáveis.

## 17. Imagem PNG embutida na fixture

O renderizador reconhece img com data:image/png;base64 no caminho HTML
estilizado. O decoder png 0.18.1 normaliza os canais para 8 bits e
preserva a transparência. O limite é de 32 KiB codificados por imagem,
256 pixels por lado, 16 tentativas e 131.072 pixels decodificados no
documento. PNG animado, entradas inválidas e recursos externos usam o
texto alternativo quando fornecido. O decoder ignora chunks textuais e
perfis ICC.

O layout posiciona as imagens junto ao texto, reduz a largura se
necessário e preserva a proporção. A fixture contém um PNG sintético de
8 por 4 pixels. O teste de IPC e o smoke Win32 verificam um pixel
magenta opaco e a composição de um pixel preto semitransparente sobre
o fundo ciano. O worker não faz requisições em nome do elemento img.

## 18. Flexbox no pipeline Win32

O motor usa Taffy 0.7.7 para distribuir itens CSS em contêineres flex
horizontais e verticais. O adaptador passa as larguras, margens,
alturas mínimas, espaçamento e fatores inteiros de crescimento e
encolhimento. A medição de texto e imagens vem do layout existente e
o mesmo rasterizador pinta nos retângulos calculados.

Os testes verificam crescimento proporcional, espaçamento, altura
dos itens e quebra de texto na coluna. A fixture inclui dois itens
coloridos em uma linha. O smoke Win32 amostra os dois no DIB nas
posições esperadas após a transferência do AppContainer.

A medição intrínseca de flex aninhado ainda usa a aproximação por
blocos. Wrap, alinhamentos configuráveis, valores percentuais e
conformidade Flexbox completa continuam pendentes.

## 19. Sessão local Win32

A opção abaixo grava checkpoints da sessão durante o uso, confirma o estado ao fechar normalmente a janela e restaura o arquivo na próxima abertura. O caminho é escolhido explicitamente e o
diretório já deve existir. O modo sem a opção continua volátil.

```powershell
.\target\release\nimbo-desktop.exe --session-file .\target\release\nimbo-lab.nms
```

O snapshot guarda abas abertas, seleção, histórico confirmado de cada
aba, favoritos e o estado de fixação do modelo. O formato versionado
aceita somente as páginas internas conhecidas e limita a quantidade de
abas e entradas. Navegações pendentes e a aba fechada mais recentemente
ficam fora do snapshot.

O processo mantém um lock Windows por arquivo enquanto a janela está
aberta. A gravação usa um temporário no mesmo diretório, sincronização
antes da troca e substituição por rename. Arquivos inválidos são
rejeitados, e uma alteração externa detectada antes de salvar é
preservada. O modo recupera o último checkpoint concluído, inclusive após encerramento abrupto.

O teste Win32 usa dois processos, fecha a primeira janela pelo mesmo
caminho de encerramento da janela normal e valida na segunda a seleção,
o endereço nativo, os favoritos e o histórico de ida e volta.

## 20. Recuperação de sessão após encerramento abrupto

A primeira alteração da sessão arma um timer Win32 de 400 ms. O handler
agrupa as alterações pendentes, encerra o timer e reaproveita a gravação
atômica. Snapshots iguais ao último confirmado não causam gravação.
Janelas ociosas não mantêm um timer periódico. Ao sair normalmente o
desktop ainda confirma o estado mais recente.

O teste inicia uma janela com arquivo sintético e espera a confirmação do
checkpoint. O processo de teste encerra esse processo ainda em execução,
sem fechar a janela normalmente. Um novo Nimbo recupera seleção, endereço,
abas, favoritos e os dois sentidos do histórico. O mesmo arquivo permanece
intacto durante essa recuperação.

Alterações após o último checkpoint concluído podem ser perdidas. O
ensaio cobre o encerramento de processo, e desligamento ou perda de
energia continuam sem homologação.

## 21. Grupos de abas no Win32

O campo de grupo aplica um nome à aba ativa com Set group. Aplicar o mesmo
nome a outra aba move essa aba para junto das demais. Ungroup remove o
vínculo da aba ativa. O prefixo do grupo aparece no rótulo da aba. Os nomes
são locais, distinguem maiúsculas e minúsculas e têm limite de 48 bytes UTF-8.

Mover uma aba entre grupos preserva sua identidade, histórico e seleção.
Reabrir a última aba fechada restaura seu grupo durante a mesma sessão.
O snapshot v2 conserva nomes e vínculos das abas abertas. Snapshots v1
continuam legíveis e são promovidos ao novo formato na próxima gravação.
Arquivos com grupos fora de ordem são rejeitados.

O teste Win32 atribui um grupo, remove o vínculo e reaplica o grupo no
controle nativo. O teste de checkpoint verifica o grupo recuperado após
encerrar o processo. O modo atual ainda não oferece cores, recolhimento
ou renomeação coletiva de grupos.

## 22. Perfis locais e janela privada

```powershell
.\target\release\nimbo-desktop.exe --profile pesquisa
.\target\release\nimbo-desktop.exe --private
```

Cada perfil usa um diretório sob LOCALAPPDATA\Nimbo\Profiles e um
snapshot e lock próprios. Os nomes usam letras ASCII, dígitos, hífen
e sublinhado, com até 32 caracteres. A seleção distingue nomes pelo
valor normalizado em minúsculas. A opção --profile-root permite
escolher a raiz de armazenamento.

O botão New private e Ctrl+Shift+N iniciam outro processo Win32 com
uma nova aba e estado em memória. Ele rejeita opções de perfil, arquivo
de sessão e transporte de laboratório. O modo privado ainda é offline.
A separação verificada abrange abas, grupos, histórico e favoritos
locais. Cookies e armazenamento de origens ainda estão pendentes.

## 23. Autorização de destino no transporte HTTPS

A camada HTTPS separa a interpretação de URI da política do diagnóstico.
A interpretação usa http::Uri, valida a autoridade e produz um host DNS
ASCII em minúsculas, a porta padrão de HTTPS e o request-target em forma
de origem. Fragmentos, credenciais, portas alternativas e autoridades
ambíguas são rejeitados.

O adaptador WinHTTP recebe somente um destino autorizado para o
diagnóstico de example.com:443 na raiz. O parâmetro público continua
sendo --probe-example. A prova unitária cobre aliases de grafia da origem,
ports, credenciais, outros hosts, caminhos e queries. Nenhum desses
casos de teste faz requisições. O diagnóstico mantém a validação TLS
nativa e o corpo fica fora do renderizador.

## 24. Prazo total do diagnóstico HTTPS

A entrada pública --probe-example supervisiona um processo filho WinHTTP
com prazo total de 20 segundos, incluindo a criação do processo. Quando o
prazo expira, o supervisor encerra o filho e espera sua saída. O prazo
independe da etapa síncrona em que o WinHTTP estiver.

O filho envia ao supervisor um frame NHP2 com status, tamanho e corpo
HTML em UTF-8. O cabeçalho tem 12 bytes e o corpo pode ter até 64 KiB.
O supervisor exige HTTP 200, corpo íntegro e UTF-8 válido. A saída de
--probe-example continua limitada a status e contagem de bytes. O corpo
fica em memória e o supervisor encerra o diagnóstico sem chamar o
renderizador. A navegação pública continua desabilitada.

No Windows x64, --probe-response-smoke confirmou a preservação do HTML
sintético entre os processos, e --probe-example recebeu HTTP 200 com
577 bytes. Os testes do frame cobrem truncamento, bytes extras, UTF-8
inválido, versão anterior e o limite de tamanho. O teste de timeout
continua usando um filho sintético sem acesso à rede.

## 25. Navegação assíncrona da fixture na janela Win32

Ao enviar nimbo://documents pela barra de endereço no smoke de transporte,
a janela inicia a carga num thread separado. A navegação é confirmada
quando os pixels passam pela validação. Uma navegação concorrente ou um
endereço diferente na barra ao receber os pixels invalida a resposta.
O broker termina a
limpeza com o prazo existente. A janela processa uma carga por vez e só
ativa o timer enquanto aguarda seu resultado.

No Windows x64, os smokes com e sem AppContainer enviaram a fixture
pela barra, mudaram para Sobre enquanto a carga estava pendente e
confirmaram que os pixels descartados não alteraram a página. A segunda
requisição confirmou Documentos e produziu os pixels esperados no DIB.
O smoke de HTTP em loopback também passou.

## 26. Largura máxima e margens CSS

O layout normal aceita max-width em pixels ou none e resolve margens
horizontais automáticas depois de aplicar o limite de largura. O parser
aceita margin com um a quatro valores e as propriedades por lado. Cada
lado participa da cascata com a especificidade e a importância da
declaração original. Os itens flex usam as mesmas propriedades por meio
do Taffy.

A medição de largura existente inclui o padding. As margens verticais
continuam sem colapso, e o parser aceita comprimentos inteiros não
negativos em pixels, além de zero e auto para margens.

No Windows x64, o smoke da fixture isolada confirmou, no frame do
renderizador e no DIB, a posição de um bloco de 40 pixels centralizado
na área de 256 pixels. A fixture também manteve as verificações
anteriores de imagem, glifos e Flexbox.

## 27. Bloqueio de chamadas Win32k no renderizador

O broker aplica o bloqueio de Win32k na criação do renderizador em
AppContainer. Antes de processar uma fixture ou iniciar um diagnóstico
TCP, o worker confirma o SID, a ausência de capabilities, o bit de
bloqueio Win32k efetivo e os limites do Job Object. O desktop segue
responsável pela apresentação GDI. A
[documentação da API de mitigação do Windows](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute)
descreve a aplicação da política na criação do processo.

No Windows x64, o smoke com a política passou até a apresentação dos
pixels no DIB. Um controle local em que o broker omitiu o atributo de
mitigação manteve o AppContainer e foi rejeitado pelo worker com zero
bytes de pixels. Os testes IPv4 e IPv6 do renderizador com a política
ativa continuam inconclusivos por timeout.

## 28. Deslocamento vertical no renderizador isolado

O worker e o broker aceitam --scroll-y com um deslocamento de até
4.096 pixels para a mesma fixture local. O renderizador calcula o
layout e limita o deslocamento ao fim do documento. Preenchimentos,
glifos e imagens são recortados no viewport. O frame NRP1 mantém
256 por 64 pixels, independentemente da altura do documento.

O controle de integração compara o frame deslocado com o recorte do
documento renderizado integralmente. O probe em AppContainer também
verifica que é possível chegar à faixa de cor no fim da fixture,
fora do frame inicial.

## 29. Rolagem da fixture na janela Win32

A janela usa o frame NRV1, que acrescenta ao frame fixo a posição
renderizada e o limite vertical. O desktop e o broker verificam se a
posição corresponde ao pedido já limitado pelo fim do documento.
Os comandos anteriores de laboratório continuam emitindo o frame NRP1.

A roda atua sobre o viewport. Com o foco na página, as setas,
Page Up, Page Down, Home e End solicitam o próximo frame. A janela
reaproveita o HTML sintético já validado, mantém uma carga em execução
e guarda apenas a posição mais recente solicitada durante a carga.
A rolagem não cria entradas no histórico. A geometria experimental
continua em 256 por 64 pixels e a posição é compartilhada na fixture
da janela.

## 30. Links locais no viewport isolado

O DOM preserva href em âncoras e o layout associa regiões visíveis ao
texto e às imagens do link. O frame NRV2 acrescenta até 64 regiões
recortadas ao viewport. Os registros contêm coordenadas e um identificador
de destino local. O broker e a janela validam os limites, o tamanho e
os identificadores antes de usar os registros. Os frames NRP1 e NRV1
continuam compatíveis com os respectivos decodificadores.

Somente os destinos das páginas internas existentes entram no frame.
Um clique completo na região usa o comando normal de navegação do
desktop, com histórico. No Windows x64, o smoke com AppContainer
confirmou que soltar o mouse fora da região preserva Documentos,
que clicar em Sobre abre a página e que Voltar retorna a Documentos.
A navegação por links externos segue pendente.

## 31. Foco de teclado nos links da fixture

O frame NRV3 inclui a ordem dos links internos no DOM e o deslocamento
para alcançá-los. Cada região visível referencia essa lista. O broker
e a janela rejeitam referências inválidas e posições além do fim
informado para a página. Os decodificadores mantêm suporte aos frames
anteriores.

Com o foco na área da página, Tab e Shift+Tab percorrem os links e
solicitam rolagem quando a região selecionada está fora da área visível.
A janela desenha o indicador com DrawFocusRect e só abre o destino
por Enter quando a região está presente no frame exibido. Após o
último link, Tab volta ao percurso normal pelos controles do Windows.
A integração com leitores de tela ainda não foi homologada.

## 32. WebAssembly no worker JavaScript isolado

O laboratório JS usa wasmi 2.0.6 para interpretar um módulo embutido que
soma dois inteiros. O script do Boa chama o módulo e grava o resultado no
DOM. O módulo não recebe importações do host nem função start. Os limites
são 16 KiB de módulo, duas páginas de memória linear, 128 elementos de
tabela e 10.000 unidades de combustível por instância.

Em 22/12/2026, no Windows x64 com Rust 1.98.1, passaram 41 testes do
laboratório JS, cinco deles de WebAssembly. Eles cobrem módulo inválido,
importações, crescimento de memória, laço infinito e argumentos que não são
i32. O probe --worker-positive executou a fixture no AppContainer, e o
worker recusou o mesmo modo fora dele. A CI usa Rust 1.100.1 e ainda não
executou esta revisão. A API WebAssembly do JavaScript e módulos vindos de
páginas continuam pendentes.

## 33. Cores CSS

O parser aceita nomes de cores CSS, transparent, hexadecimal de 3, 4, 6 e 8
dígitos e rgb() ou rgba() com vírgulas ou espaços, incluindo porcentagens e
alfa. A leitura de nomes e hexadecimais vem do cssparser já presente no
lockfile. A forma abreviada background aceita somente uma cor ou none.
Imagens, gradientes, hsl() e currentcolor continuam pendentes. As folhas
estritas das fixtures legadas aceitam os nomes e hexadecimais novos, mas não
as funções rgb().

Em 22/12/2026, no Windows x64 com Rust 1.85.1, passaram 168 testes do
workspace. A fixture de transporte usa rgb(255 0 0) e lime, e o smoke
conferiu essas cores no DIB com e sem AppContainer.
