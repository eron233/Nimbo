# Nimbo para desktop

Janela do navegador sobre o motor Servo. Requer Rust 1.95; a primeira compilação é longa, pois inclui o Servo.

```sh
cargo run --release --locked -- http://localhost:3000
cargo test --release --locked
```

- `--private`: nada fica salvo ao fechar.
- `--profile PASTA`: onde ficam favoritos, histórico, ajustes e dados de sites.
- Listas extras de bloqueio: arquivos `.txt` na pasta `filters` do perfil.

## Sites externos

Só endereços deste computador abrem. O Servo 0.9 não oferece isolamento de processos utilizável no Windows nem no Linux, então uma falha explorada no motor teria acesso à conta do usuário. O recurso de compilação `public-web` remove a trava; serve só para desenvolvimento e não deve ser distribuído.

## Limites conhecidos do Servo 0.9

- Redirecionamentos chegam ao navegador com o endereço original. A trava de sites externos age também na conexão; o bloqueador de anúncios não vê o destino.
- Uma página que cai em segundo plano só é percebida na interação seguinte.
- Sem interface para downloads e para busca na página.
