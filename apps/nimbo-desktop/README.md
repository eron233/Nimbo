# Nimbo para desktop

Janela do navegador sobre o motor Servo. Requer Rust 1.95; a primeira compilação é longa, pois inclui o Servo.

```sh
cargo run --release --locked -- http://localhost:3000
cargo test --release --locked
```

- `--private`: nada fica salvo ao fechar.
- `--profile PASTA`: onde ficam favoritos, histórico, ajustes e dados de sites.
- Listas extras de bloqueio: arquivos `.txt` na pasta `filters` do perfil.

No Windows, o Nimbo desenha com Direct3D 11 por meio do ANGLE. `windows/package.ps1` reúne `nimbo.exe` com `libEGL.dll` e `libGLESv2.dll`, que precisam ficar na mesma pasta; `windows/smoke.ps1` abre esse pacote e confere a tela.

## Memória

- Só as páginas a um passo de distância no histórico da aba ficam vivas; voltar mais do que isso recarrega a página, e o que foi digitado nela se perde.
- A coleta de lixo do JavaScript roda mais cedo que no padrão do Servo.

Efeito medido em Linux virtual, depois de 15 páginas pesadas na mesma aba, em memória privada da árvore de processos: de 714 MiB para 302 a 316 MiB. Uma página que cria objetos sem parar gastou de 7% a 15% mais CPU. Os limites ficam em `limit_memory`, em `src/engine.rs`.

## Código de terceiros alterado

`vendor/surfman` é o surfman 0.14.0 com uma mudança em `src/angle/connection.rs`: sem ela, um PC só com vídeo Intel pode desenhar pelo processador. Exemplos e documentação do pacote original foram retirados.

## Sites externos

Só endereços deste computador abrem. O Servo 0.9 não oferece isolamento de processos utilizável no Windows nem no Linux, então uma falha explorada no motor teria acesso à conta do usuário. O recurso de compilação `public-web` remove a trava; serve só para desenvolvimento e não deve ser distribuído.

## Limites conhecidos do Servo 0.9

- Redirecionamentos chegam ao navegador com o endereço original. A trava de sites externos age também na conexão; o bloqueador de anúncios não vê o destino.
- Uma página que cai em segundo plano só é percebida na interação seguinte.
- Fora do Windows, encerrar o navegador à força deixa os processos das páginas abertos.
- `take_screenshot` às vezes nunca responde; os testes leem os pixels desenhados.
- Sem downloads, gerenciador de senhas e extensões. Do Chrome e do Edge, só importa favoritos.
- A busca na página roda dentro da própria página: um site malicioso pode ver o texto buscado e falsear a contagem. Não alcança quadros (`iframe`).
