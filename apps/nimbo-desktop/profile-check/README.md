# Perfil e migração: ensaios Windows

O harness importa diretamente os módulos Rust de perfil, endereço e argumentos do aplicativo,
sem compilar Servo. Execute no Windows:

```powershell
cargo +1.95.0 test --locked --manifest-path apps/nimbo-desktop/profile-check/Cargo.toml --lib
```

Os fixtures são sintéticos; não abrir perfis reais em testes.

## Histórico: importação explícita de arquivo Chrome

1. Na própria conta, exporte apenas a categoria de histórico do Chrome usando
   as opções de exportação do Google; mantenha o arquivo privado.
2. Extraia o arquivo JSON de histórico e escolha um perfil persistente do Nimbo.
3. Com o Nimbo fechado, use o caminho explicitamente escolhido:

```powershell
nimbo.exe --profile "C:\Users\Synthetic\NimboProfile" --import-history "C:\Synthetic\History.json"
```

O importador lê apenas `Browser History` no JSON documentado pelo Google,
com URL, título e timestamp Unix em microssegundos (convertido para segundos).
A origem não é alterada. Apenas os registros HTTP(S) sem credenciais na URL são
aceitos, mesclados sem duplicar URL/segundo e limitados aos 5.000 mais recentes.
A importação é transacional, tem limite de arquivo de 32 MiB e não roda no modo
privado. O resumo exibe somente contagens. Itens criptografados são ignorados;
não há extração de chaves, banco de dados do navegador, cookies, logins,
autofill ou chamadas de rede.

O formato de exportação de histórico do Edge não foi validado e não é aceito
por este recurso; os favoritos do Edge continuam usando a importação
separada de Bookmarks. Seleção por interface gráfica e testes com uma
exportação consentida permanecem pendentes.

Fontes primárias:
- [Google: exportar dados do Chrome](https://support.google.com/chrome/answer/10248834)
- [Google: formato History da exportação](https://developers.google.com/data-portability/schema-reference/chrome)
- [Microsoft: histórico no Edge](https://support.microsoft.com/en-us/edge/view-and-delete-browser-history-in-microsoft-edge)
