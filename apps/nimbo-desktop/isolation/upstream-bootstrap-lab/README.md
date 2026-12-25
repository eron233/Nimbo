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
