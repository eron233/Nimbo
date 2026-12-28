# Laboratório Windows: bootstrap com endpoints reais de ipc-channel

Fonte upstream: pacote crates.io `ipc-channel` 0.23.2, SHA-256
`65bc10d8e621bb8225c07c04b8e650c4a1b35fff5de8f5ede8facc6c795e5fcc`,
licença MIT ou Apache-2.0. O patch local não troca o motor, não modifica
o Cargo.lock do desktop e não é aplicado ao runtime do Servo. O código
upstream é baixado apenas para este laboratório; a pasta gerada `vendor/`
não é versionada.

Em um runner Windows descartável com Rust 1.95.0:

```powershell
./prepare-and-test.ps1
```

A prova cria os **verdadeiros endpoints Windows** da função
`ipc-channel::platform::channel()` no navegador, exporta os handles
possuídos de endpoints novos, entrega por `IpcPageBridge`/AppContainer e
importa no subprocesso. Ambos os lados trocam uma mensagem one-shot;
o formulário tem apenas comprimento u32 little-endian + até 4096 bytes.
A recepção é overlapped, tem prazo máximo explícito, cancela e espera o
término do I/O antes de soltar memória. O teste também rejeita comprimento
u32::MAX e verifica prazo com emissor silencioso. Nenhuma abertura de
processo pelo PID, OOB legado ou busca de pipe por nome pelo filho é chamada
nesse caminho.

O transporte de bootstrap não é o protocolo geral do Servo: ainda será
necessário adaptar `OsIpcSender::send`, `MessageReader::get_message`,
`OsOpaqueIpcChannel` e `OsIpcSharedMemory` para capacidades, recursos
tipados e limites; adaptar o handshake de `spawn_multiprocess`/
`servo::run_content_process`; criar canais/mapeamentos exclusivamente no
broker, e mediar tráfego de rede/arquivos/storage. O emissor one-shot é
restrito a endpoint novo, mensagem pequena e única; **não** é sender
geral com backpressure. A navegação pública continua bloqueada.

O patch foi aplicado localmente a uma cópia limpa da crate (hash conferido)
e compilado com `cargo check --locked --offline --target x86_64-pc-windows-msvc`
usando Rust 1.95.0. A execução em Windows depende do runner de CI.

## Packet de inicialização real (`UnprivilegedContent`)

O segundo patch separa o formato postcard usado pelo `IpcSender<T>::send`
da transferência de handles via OOB legado. `windows_encode_content<T>`
exporta bytes, endpoints com papel verdadeiro e mapeamentos com comprimento
conhecido para o broker; `windows_decode_content<T>` reconstitui os tipos
originais no filho. Índices inexistentes/duplicados, papéis trocados, bytes
extras e recursos não consumidos são rejeitados. Os recursos são fechados
por RAII nas falhas. `offer_content` e `receive_content` usam a ponte já
validada, com primeiro mapeamento contendo o payload e os restantes os
campos `IpcSharedMemory`, limite agregado de 8 MiB e 64 recursos (incluindo
payload). A recepção confia **somente** na configuração do navegador,
não em valores de um filho. As regiões são mapeadas com tamanho explícito.

O laboratório expande a prova Windows: um AppContainer recebe uma tupla
aninhada que utiliza as implementações serde upstream reais de `IpcSender`,
`IpcReceiver` e `IpcSharedMemory`, incluindo um payload de 32 KiB. Os
endpoints fazem uma troca local ao filho; nenhum pacote legado do filho
viaja para o navegador. Os testes de rejeição são locais. Isso verifica o
adaptador empregado para transportar a estrutura real do Servo, mas não
substitui o teste de `UnprivilegedContent` e não inicia ScriptThread ou WebView
isolado. Em especial, os canais exportados são da inicialização, com receptores
novos, não endpoints arbitrários já utilizados. O IPC normal continua
exigindo revisão de autorização, framing, OOB e shared memory antes de aceitar
tráfego de uma página comprometida. Não habilita navegação pública.

## Prova de entrada do Servo 0.9 (separada, cara; Windows)

`./prepare-servo-probe.ps1 -DisposableCheckout` baixa os pacotes exatos
`servo`, `servo-constellation`, `servo-base` 0.9.0, confere os SHA-256 do
lock do desktop e aplica os três patches de prova. Em um checkout descartável
acrescenta somente temporariamente os patches e alvo de teste ao Cargo.toml,
restaurando manifesto, lock e teste ao final. Não usa esse caminho para o
binário de distribuição. O build recompila dependências reversas do Servo e
precisa do runner Windows do desktop; não faz parte do CI leve da ponte.

A prova instrumenta o ponto **real** `EventLoop::spawn_in_process` da constellation,
imediatamente antes de `spawn_multiprocess`, quando acaba de criar o
`UnprivilegedContent::ScriptEventLoop`. A callback envia esse valor real pelo
broker e inicia o próprio executável de teste com o `--content-process`
original, dentro de AppContainer. O filho chama o verdadeiro
`servo::run_content_process` com hook de recepção instalado; o valor real é
decodificado e seus `Opts`/`Preferences` inicializados. A etapa adicional
inicializa e encerra o motor JavaScript real por `script::init()` após
descartar o pacote e seus endpoints. A execução termina antes de
`ScriptThread`, IPC runtime, mídia, profiler cross-process ou script de página.
O filho verifica o marcador de conclusão definido somente após a destruição
do `JSEngineSetup`; a [CI Windows de `5986386`](https://github.com/eron233/Nimbo/actions/runs/51925541162) confirmou esse ciclo real.

A [CI Windows de `a2efaa6`](https://github.com/eron233/Nimbo/actions/runs/51929060837)
confirmou a prova síncrona de posse/remoção no `ProcessManager` real. A nova
etapa mantém o dono da ponte/Job no gerenciador, registra um receptor Crossbeam
exclusivamente local, e observa a saída em uma thread independente, com prazo
de 30 s, usando um handle duplicado apenas para espera e consulta (não herdável,
sem reabrir por PID). O resultado tipado local chega antes da notificação;
`Constellation::handle_request` seleciona a notificação real e executa
`RemoveProcess`, sem esperar pelo filho nem usar o lifeline IPC legado.
O callback verifica a destruição do dono, confirma sucesso só com saída zero;
desconexão, erro, timeout ou encerramento antecipado encerram a posse e
reportam falha. A prova tem um único observador, não é um escalonador de
produção nem mediação de recursos. A [CI de `6c8d3fd`](https://github.com/eron233/Nimbo/actions/runs/51932079617) confirmou o encerramento assíncrono real. O pai recusa
continuar a criação do WebView e, enquanto o hook está instalado, todo spawn
legado é recusado, inclusive de ServiceWorker. Não existe
uma simulação do tipo `UnprivilegedContent` nessa prova.

### Primeiro pedido tipado de runtime: namespace

A prova agora mantém um endpoint de solicitação restrito e uma resposta
one-shot, criados no navegador e entregues pelo broker. O pedido aceito é uma
constante de quatro bytes, sem ID, canal de resposta, PID, objeto ou OOB.
A tabela `ScopedRuntimePage` atribui uma autorização de uso único ao receptor;
qualquer falha consome/revoga o endpoint. Apenas o pedido exato pode chamar o
alocador real `Constellation::next_pipeline_namespace_id`, uma vez por prova;
a resposta tem quatro bytes e nenhum canal/objeto. No filho, o tipo real
`PipelineNamespaceId` é instalado e dois `PipelineId` distintos são gerados
localmente, antes de inicializar JavaScript. Não se chama o
`PipelineNamespaceInstaller` legado, que usaria um `GenericSender` serializado.
Namespace é identidade de objetos, não autorização de origem ou recurso.
A troca ainda ocorre durante a inicialização limitada da prova (não é
um despacho assíncrono geral). A [CI de `76fd387`](https://github.com/eron233/Nimbo/actions/runs/51935562473) confirmou essa solicitação real; nenhuma execução
normal de script, rede, armazenamento ou outros pedidos foi liberada.

### Primeiro recurso imutável mediado: ícone de imagem quebrada

O `ResourceBytes` real que a constellation carrega de `BrokenImageIcon` é
removido do pacote inicial somente no caminho de prova. O filho precisa
confirmar o campo inicial vazio. Depois de concluir o pedido de namespace, um
segundo receptor dedicado, com escopo diferente, permite exatamente uma
solicitação fixa para esse ícone (nenhum caminho, URL ou seletor arbitrário).
A resposta é limitada aos 144 bytes esperados do `rippy.png` da versão
bloqueada `servo-default-resources` 0.9.0; o PNG tem 20 × 20. O navegador e
o filho verificam SHA-256 contra o recurso do pacote publicado e verificado
(`af1a902c40275cae0a08ded086b7990444eef5dcdd11e5b27aba20125c1c8d0f`),
usando o provedor já ligado ao binário. O filho reconstrói o campo
`ResourceBytes` original sem leitura de arquivo, fallback ou consulta ao
leitor de recursos. A prova termina antes de criar `ImageCacheFactoryImpl`,
`ScriptThread` ou iniciar rede. O protocolo não é um serviço geral de arquivos.
A [CI Windows de `ab34ed9`](https://github.com/eron233/Nimbo/actions/runs/51938674273) confirmou essa transferência.

### Primeiro documento obtido pela rede mediada

Uma terceira operação fixa e de uso único, distinta de namespace e ícone,
solicita o documento sintético de teste. Só o navegador inicia o servidor
IPv4 `127.0.0.1` em porta efêmera; o filho não informa URL, método, origem,
header ou credencial. A callback usa o `ResourceThreads` real do estado da
constellation e `net_traits::fetch_async`, com GET, origem do fixture, sem
credenciais, sem cache, sem service worker e sem seguir redirects. O event
loop do embedder continua respondendo ao interceptor. O servidor e a captura
possuem prazos e limites; URL final, HTTP 200, tipo HTML e bytes esperados são
verificados e cancela-se a requisição na falha. A resposta atravessa o receptor
de escopo dedicado como bytes, sem execução de HTML/JS ou rede do filho.
A [CI Windows de `fe380832`](https://github.com/eron233/Nimbo/actions/runs/51942216257) confirmou essa entrega real. Isso não é autorização de navegação geral.

### Prova de página inteira em um AppContainer separado

Após o primeiro processo terminar a prova de rede mediada, o navegador
entrega os mesmos bytes efetivamente obtidos do servidor local a um segundo
AppContainer novo. Esse processo não recebe o `UnprivilegedContent` nem os
canais de rede/armazenamento/paint do primeiro motor; recebe exclusivamente
o documento fixo pelo broker de inicialização. Ele valida os bytes e inicia
uma instância Servo completa em modo interno `multiprocess:false`, com
armazenamento temporário e gate público mantido fechado. A página é carregada
por `data:` (sem acesso direto a arquivo ou servidor), verifica título, DOM e
geometria CSS, e lê pixels do compositor real. Um clique DOM controlado por
JavaScript deve alterar a cor; a segunda leitura real verifica a alteração.
O pai exige término com código zero e o marcador de renderização. Não há
bitmap fabricado ou renderização feita fora do AppContainer.

A [rodada Windows de `10ee86d`](https://github.com/eron233/Nimbo/actions/runs/51948888421) chegou ao estágio 11 (encerramento do motor), após conferir todos os pixels e a interação JavaScript. O watchdog encerrou com falha, portanto o ciclo integral ainda não passou. O laboratório agora aplica também a mesma correção de vida útil de leituras IOCP já testada no desktop, com seu teste de regressão no pacote gerado; drena eventos e encerra a WebView antes de solicitar o encerramento normal do Servo. A validação Windows da correção continua pendente.

Nota de 28/12/2026: o desktop encontrou a mesma parada no encerramento ao rodar o
Servo em processo único dentro do AppContainer e a corrigiu no produto vendorizando
`servo-constellation` 0.9.0 (o roteador IPC só é desligado se foi iniciado); ver
`vendor/servo-constellation/README-NIMBO.md`. O patch de prova deste laboratório
continua separado.

Essa prova separada mede viabilidade de execução isolada da instância completa,
não o modelo de produção de renderizadores por origem. Não comprova navegação
pública, IPC normal isolado, compatibilidade geral, acesso seguro a recursos
privilegiados ou interface final. Execução integrada no Windows ainda pendente.

Ao desserializar o conteúdo, `servo-base::generic_channel::use_ipc()`
ainda não pode consultar `Opts`: o Servo original inicializa opções
**depois** de receber o conteúdo. Os tipos GenericSender/Receiver/Callback/
LazyCallback/SharedMemory têm variantes InProcess/Crossbeam que convertem
endereços serializados em ponteiros; o patch força IPC dentro do escopo TLS
de bootstrap, sem gravar decisão temporária no cache `OnceLock`. Assim as
variantes locais são recusadas inclusive antes da inicialização das opções.
O escopo fecha os recursos locais restantes mesmo quando uma implementação
serde falha, e exporta apenas receptores novos sem leituras assíncronas ou
bytes pendentes. Isso não torna seguro o protocolo IPC normal, que ainda
precisa de controle de capacidades, validação de mensagens, direções,
revisão de direitos de memória compartilhada e autoridades por origem.

A prova full-engine não foi compilada/executada neste executor cloud (não
há capacidade para construir Servo). O recorte independente de
ipc-channel + adaptador foi verificado com `cargo check --locked --offline
--target x86_64-pc-windows-msvc`; execução do teste full-engine depende de
runner Windows com a cadeia completa do desktop. Não tratar como evidência
até o log de saída zero, nem remover o gate de navegação pública.

CI dedicada: workflow `Servo isolated content bootstrap probe`, acionada manualmente (`workflow_dispatch`) ou por mudanças só nos arquivos da prova, em Windows Server 2022 com Rust 1.95.0. Reaproveita
read-only o cache do desktop, não publica cache de build experimental e
preserva diagnósticos do compilador. O manifesto temporário conserva `vault`
nas exclusões existentes e o patch `servo-net`. Nenhuma alteração no workflow
normal do desktop.

## Recorte de transporte runtime Windows: dados apenas, sem OOB

O terceiro patch `ipc-channel-0.23.2-runtime.patch` acrescenta um modo
explícito **child → broker** ao `MessageReader` real da crate. A criação
usa `platform::channel()` original; o endpoint emissor é entregue pelo
broker por capacidade, o receptor mantém o estado privado. Neste modo,
`get_message` seleciona o parser restrito **antes** de `Message::from_bytes`,
`oob_data`, `recover_handles`, `OpenProcess`, `DuplicateHandle` ou
`MapViewOfFile`. O header é lido com endian explícito (dois `u32` LE,
8 bytes), exige `oob_len = 0`, limita o payload a 64 KiB e valida os
comprimentos antes de alocar/ler o corpo. Ausência de corpo, header ou
payload incompleto respeita um único prazo e cancela/espera o I/O; qualquer
falha fecha definitivamente o receptor. Frames válidos podem ser repetidos,
inclusive de tamanho zero. O sender não aceita handles e não fragmenta;
qualquer escrita parcial o revoga. O receptor jamais desserializa o conteúdo
genérico: só entrega bytes para um verificador de mensagens autorizado.

O executável independente `runtime-safety` é executado por
`prepare-and-test.ps1` após o bootstrap anterior. Um AppContainer recebe seis
endpoints reais e escreve dados válidos, uma estrutura postcard com a forma
exata do OOB legado (PID, handle de canal, região de memória com comprimento
forjado e large-data receiver), headers com `u32::MAX`/payload acima do teto,
e dados incompletos. O receptor deve rejeitar as declarações hostis antes de
ler seus corpos e se fechar sem fallback, enquanto os frames válidos de até
64 KiB são recebidos. O teste de prazo mantém o emissor aberto. Nenhum número
de handle forjado é usado para abrir ou mapear recursos.

Este modo **não é a integração do runtime do Servo**: o sender síncrono foi
restrito à direção filho → broker, não serve como envio privilegiado a um
filho que não lê; não há `IpcReceiverSet`, roteamento de mensagens,
capabilities OOB em tempo de execução, mensagens validadas por origem nem
transferência de memória compartilhada. Não há mudança no leitor legado
para endpoints de uso normal, e os canais importados no bootstrap do Servo
não se tornam restritos automaticamente. A próxima etapa deve registrar
cada endpoint na fronteira correta e substituir as mensagens com OOB por
identificadores de capacidades brokerados (sem PIDs no wire), além de validar
payload antes de desserialização e executar provas de autoridade por origem.
Não iniciar ScriptThread nem liberar navegação pública com o recorte isolado.

### Associação de contexto ao receptor de runtime

A biblioteca `nimbo-isolation` passa a ter uma tabela reutilizável de
receptores de runtime, com identidade criada no processo do navegador,
posse do endpoint, escopo imutável atribuído pelo navegador, quantidade
limitada de receptores e revogação na falha de recepção. A tabela não
desserializa identificadores do filho nem escolhe origem a partir do
conteúdo do frame. Cada conexão deve possuir sua própria tabela; seu
encerramento descarta todos os endpoints restantes. A substituição de um
endpoint requer uma nova identidade. A identidade é local ao processo,
não uma capability que possa ser enviada pelo wire.

A prova Windows utiliza a tabela com dois receptores reais do transporte
restrito, com escopos sintéticos distintos, verifica múltiplas mensagens e
confirma que o endpoint revogado não pode mais ser lido. Os quatro testes
da tabela cobrem escopo, revogação, falha de leitura, limites, descarte e
identidade entre tabelas. A [CI Windows da revisão `d3ec3fb`](https://github.com/eron233/Nimbo/actions/runs/51916129094) aprovou 19 testes (5+9+5) e confirmou múltiplos frames, escopos independentes e revogação no laboratório IPC real. Os escopos do laboratório não são
origens autenticadas do Servo: integração com a constellation,
atribuição de origem real, validação de mensagens, mediação de recursos
e ciclo de vida completo continuam pendentes. Não altera o motor
distribuído nem habilita a navegação pública.

### Encerramento do contexto de runtime junto com a conexão

`ScopedRuntimePage` reúne a ponte de controle e a tabela de receptores
num único dono. O fechamento é terminal e libera os receptores; a tabela
não pode receber novas inscrições após fechar. Antes de registrar, oferecer
recursos ou receber frames, o wrapper verifica se o processo ainda está
vivo. Falha na preparação/controle ou saída observada pelo método
`wait` revoga o contexto inteiro. Uma falha restrita à recepção ainda
revoga aquele receptor. Não há thread de polling: o chamador precisa
observar o término, usar prazos de I/O e construir corretamente os pares
de endpoints e seus escopos. Não há entrega de autoridade baseada em
dados do filho.

O teste de ciclo de vida da tabela falhou antes do fechamento terminal e
passou após a correção. O laboratório Windows registra os dois receptores
positivos antes de oferecer seus endpoints; mantém um registro até a
saída natural do filho e verifica recusa de leitura/registro posterior.
O teste existente da ponte também confirma que uma falha de controle
libera a posse de um receptor registrado. A [CI Windows da revisão `ed791f9`](https://github.com/eron233/Nimbo/actions/runs/51922481050) passou 20 testes (6+9+5) e confirmou as duas revogações na ponte real de laboratório. Isso não integra as mensagens normais do Servo,
não cria isolamento por origem e não libera navegação pública.
