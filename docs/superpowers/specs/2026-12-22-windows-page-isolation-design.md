# Isolamento das páginas no Windows

Estado em 25/12/2026: implementação parcial; a navegação pública continua bloqueada.
O lançador AppContainer + Job Object independente em `apps/nimbo-desktop/isolation`
passou nos controles de processo no Windows ([CI do commit d348587](https://github.com/eron233/Nimbo/actions/runs/51032630731)).
A tabela de permissões do broker (`src/transfer.rs`) já emite tokens aleatórios de 128 bits
por conexão, limita a quantidade e a validade, revoga na desconexão e impede uso cruzado
ou repetido. Cinco testes da tabela passaram no Linux e na [CI Windows](https://github.com/eron233/Nimbo/actions/runs/51859279542).
O laboratório agora também possui `ControlledPage`: pipes privados com lista explícita
de handles herdáveis, identidade guardada pelo broker, leitura temporizada e duplicação
para o handle de processo retido de CreateProcessW, nunca um PID fornecido pela página.
O teste de controle tenta transferir um arquivo sintético somente leitura, rejeita
tokens cruzados, forjados e repetidos, e verifica prazo e limite do frame. A compilação
cruzada para Windows x64 com Rust 1.95.0 passou; a execução depende da CI Windows.
A [execução real Windows](https://github.com/eron233/Nimbo/actions/runs/51859742832) comprovou a transferência de arquivo somente leitura e a recusa de permissões inválidas.
O canal passa agora a usar escrita overlapped com deadline e cancelamento, conexão de instância única criada e validada pelo browser antes de herdar o lado leitor, revogação após falha/fragmento incompleto e descarte de stderr não confiável para evitar saturação. A compilação cruzada e a [execução Windows](https://github.com/eron233/Nimbo/actions/runs/51861660416) passaram, incluindo saturação, fragmento incompleto e excesso de diagnóstico.
O recorte de protocolo OOB (`isolation/src/ipc_oob.rs`) usa somente tokens opacos, com limite de 64 recursos e lote atômico vinculado ao destinatário; o broker conserva localmente papel de canal, tipo e tamanho de mapeamento. A compilação Windows x64 dos novos testes passou; falta execução CI e ligar este contrato ao transporte real e às validações de tipos/permissões dos handles Windows.
Ainda falta adaptar o IPC real do Servo, tratar fluxo concorrente e protocolo completo,
integrar o lançador e validar mensagens de rede, arquivos e armazenamento.
Nenhum resultado do laboratório comprova a integração ao Servo.

## Problema

Uma falha explorada no motor dá ao site o mesmo poder do processo da página. Hoje esse processo é comum: lê os arquivos do usuário, abre conexões e inicia programas. No Windows, o Servo 0.9 cria a página com `Process::Unsandboxed` (`servo-constellation`, `sandboxing.rs`).

Restringir só o processo não resolve. O `ipc-channel` 0.23.2 troca handles abrindo o processo do outro lado com `PROCESS_DUP_HANDLE` (`platform/windows/mod.rs`, `recover_handles` e `get_pipe_server_process_handle_and_pid`). Se a página tem esse direito sobre o navegador, ela copia qualquer handle dele e escapa. Se não tem, o canal para de funcionar.

## Desenho

1. **Início em duas etapas.** O processo que o Servo cria não executa a página: ele abre outro `nimbo.exe` em AppContainer sem capacidades, dentro de um Job Object que proíbe processos filhos, repassa o canal e termina junto com ele. Assim o Servo não muda. O laboratório `experiments/js` já inicia um processo em AppContainer e é o ponto de partida.
2. **Troca de handles só pelo navegador.** Cópia alterada do `ipc-channel`:
   - do navegador para a página: a mensagem leva um código aleatório de 128 bits no lugar do handle; a página o apresenta ao navegador, que copia aquele handle para ela uma única vez;
   - da página para o navegador: o navegador busca o handle no processo da página;
   - o navegador nunca usa um número de processo vindo da mensagem: identifica a página pela conexão. Sem isso, uma página poderia fazê-lo copiar um handle dele mesmo.
3. **Pedidos da página não são confiáveis.** Arquivos locais, armazenamento e rede são atendidos pelo navegador; cada pedido deve ser conferido contra o site daquele processo. Falta inventariar essas mensagens no Servo.

## Provas exigidas no CI do Windows

Um programa de teste entra pelo mesmo caminho das páginas, já no lugar do atacante, e tenta:

| Tentativa | Resultado exigido |
| --- | --- |
| Ler e gravar um arquivo sintético do usuário | Negado |
| Abrir o navegador com `PROCESS_DUP_HANDLE` | Negado |
| Conectar por TCP a outro endereço | Negado |
| Iniciar outro programa | Negado |
| Usar um código de handle repetido, inventado ou de outra página | Negado |
| Pedir pelo canal um arquivo local a partir de uma página da internet | Negado |

Cada tentativa também roda sem o isolamento, onde precisa funcionar; senão o teste não prova nada. Além disso, `tests/engine.rs` e `windows/smoke.ps1` devem passar com o isolamento ligado, e a memória por página não pode crescer mais que o processo intermediário.

## Ordem

1. Programa de teste e controles sem isolamento.
2. Troca de handles pelo navegador, ainda sem AppContainer.
3. AppContainer e Job Object.
4. Inventário e verificação dos pedidos da página.
5. Revisão do mantenedor antes de liberar a navegação pública.
