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

## Troca de favoritos HTML e exportação de histórico

As APIs de perfil `import_bookmarks_html`, `export_bookmarks_html` e
`export_chrome_history` permitem selecionar arquivos locais explicitamente.
A implementação não abre HTML em um motor web e não acessa a conta de outro
navegador, autenticação, senhas ou cookies. Não há chamadas de rede.

- Favoritos: subconjunto UTF-8 do formato Netscape usado por Chrome, Firefox e
  Edge, com registros de âncora em linhas e atributos entre aspas, títulos e
  entidades HTML comuns. Pastas são achatadas, pois o perfil atual é plano;
  tags, ícones e outros metadados são ignorados. Arquivos arbitrários,
  estruturas inválidas ou conteúdo não suportado podem ser recusados.
- Importação HTML: até 8 MiB e 10.000 registros; URLs HTTP(S) válidas sem
  usuário/senha; deduplicação e persistência do lote antes de mudar a memória.
- Exportação HTML: novos arquivos, até 8 MiB e 10.000 registros válidos.
  Histórico: novo JSON com até 5.000 visitas e no máximo 32 MiB, no esquema
  aceito pelo importador Chrome do Nimbo (não é uma função de importação do
  Chrome).
- Exportações nunca sobrescrevem um arquivo existente e são publicadas por
  hard link após sincronização do temporário. Se o volume não suporta hard
  links, a exportação falha sem criar um destino parcial. Usar volume local NTFS.
- Modo privado rejeita todas essas operações antes de acessar o disco.
  Selecionar e guardar as exportações em local privado: títulos e URLs podem
  conter dados pessoais e até informações sensíveis em parâmetros de consulta.

Os fixtures sintéticos cobrem sintaxes de exportação comuns e ida/volta Nimbo,
não homologação com os aplicativos Chrome/Firefox/Edge reais. Interface
gráfica de seleção/integração depende do fluxo do aplicativo.

Referências:
- [Google: importar e exportar favoritos HTML](https://support.google.com/chrome/answer/96816)
- [Mozilla: exportar favoritos Firefox em HTML](https://support.mozilla.org/en-US/kb/export-firefox-bookmarks-to-backup-or-transfer)
- [Microsoft: importar favoritos HTML no Edge](https://support.microsoft.com/en-us/edge/import-your-favorites-and-passwords-in-microsoft-edge)

### Verificação nativa do fluxo de migração

Em um desktop Windows x64 exclusivo para testes, com o pacote Nimbo montado,
`windows/import-dialog-smoke.ps1 -ExclusiveDesktop` abre o seletor real nas
Configurações, cancela e verifica ausência de alteração, depois seleciona
arquivos sintéticos JSON e HTML via UI Automation e confere os registros
persistidos, a deduplicação, a rejeição de URLs impróprias e a integridade das
origens. Também verifica que o perfil privado não materializa pasta nem oferece
controles habilitados de importação/exportação. Se o seletor ou o controle
esperado não puder ser identificado, o teste falha sem enviar o caminho de
outro arquivo ou interagir com outra janela.

A validação dos caminhos de intercâmbio também recusa letras de unidades de
rede mapeadas antes de percorrer os ancestrais do caminho, além das recusas
de UNC, namespace de dispositivo, fluxos alternativos e pontos de reanálise.
Os testes de política de unidade usam valores sintéticos, sem consultar uma
unidade remota real.

### Lease exclusivo do perfil persistente (Windows)

Antes de `Profile::open`, o executável adquire um handle exclusivo para
`nimbo-profile.lock` na raiz do perfil e mantém o handle até a destruição
do App/Browser/Servo. Não trunca nem remove o arquivo: o nome persistente não
representa posse, e o sistema operacional libera o handle ao sair ou falhar.
Janela privada e processo filho de conteúdo não adquirem esse lock. O teste
real de compartilhamento do Windows cobre segunda aquisição bloqueada, outro
perfil permitido e reabertura após drop. Há também verificação de diretório
indevido e de symlink quando a permissão do executor permite criá-lo.

O lock evita escritores simultâneos acidentais desse mesmo perfil. Não é
sandbox, não resolve todas as raízes sobrepostas entre perfis arbitrários e
não substitui a homologação prática de cookies/storage entre processos.
