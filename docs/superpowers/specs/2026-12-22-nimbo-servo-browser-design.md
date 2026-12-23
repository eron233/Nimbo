# Nimbo sobre Servo — design

Aprovado pelo mantenedor em 2026-12-22 ("pode adotar o Servo e seguir com o plano no dev").

**Intenção.** Sair do laboratório e ter um navegador utilizável: familiar para quem usa o Chrome, leve, sem coleta de dados, e futuro navegador padrão do Gênesis OS.

## Abordagens consideradas

| Caminho | Troca |
| --- | --- |
| **Servo (escolhido)** | Motor real, quase todo em Rust; traz SpiderMonkey (C++), e parte dos sites falha |
| Montar com peças Rust menores | Tende a ser mais leve; sites modernos quebram por muito tempo |
| Continuar do zero | Controle total; anos até o uso diário |

## Objetivos

- Janela com abas, barra de endereço com pesquisa, favoritos, histórico, sessão restaurada e temas.
- Bloqueio de anúncios e rastreadores ativo por padrão; zero telemetria; dados só no perfil local.
- Abas paradas são suspensas, protegendo as que tocam áudio, estão fixadas ou visíveis.
- Páginas internas (nova aba, histórico, ajustes) desenhadas pela interface, sem gastar um processo web.
- Motor acessado só em `browser.rs`, `input.rs` e `ui.rs`; política, perfil e abas não o conhecem.

## Restrições

- Rust no código próprio. A aplicação fica em `apps/nimbo-desktop`, com workspace separado: o núcleo de laboratório segue offline e sem dependências.
- Windows x64 é o alvo do produto. O Linux serve para desenvolver e testar.
- **Sites externos ficam bloqueados por padrão.** O Servo 0.9 não isola processos de conteúdo no Windows (`spawn_multiprocess` usa `Process::Unsandboxed`), e no Linux o filtro do `gaol` 0.2.1 encerra a página ao iniciar (não permite `prlimit64`). Processos separados contêm falhas, mas não são uma barreira de segurança. A liberação é o recurso de compilação `public-web`, e só deve virar padrão quando o isolamento passar nos testes no Windows.
- Servo é MPL-2.0: arquivos dele que forem modificados precisam ter o código publicado.

## Fora desta entrega

Downloads (a API do Servo 0.9 não entrega respostas ao aplicativo), extensões, senhas, importação do Chrome, sincronização, instalador e alvo Gênesis.
Não é objetivo afirmar superioridade ao Chrome sem medição no hardware de referência.
