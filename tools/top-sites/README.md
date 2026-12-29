# Nimbo nos sites mais visitados do Brasil

Teste no Windows (CI, workflow `top-sites.yml`) que abre a página inicial pública de 50 sites, sem login, sem digitar e sem clicar na página, no Nimbo dentro do AppContainer e, quando pedido, no Chrome da mesma máquina. Para cada site guarda o título da janela, se o navegador sobreviveu, memória e CPU da árvore de processos inteira, e um print da janela (miniaturas em base64 no log, entre linhas `@@THUMB`, porque nem todo lugar que lê o resultado consegue baixar os artifacts).

- Lista: `sites.json`, do ranking da Similarweb para o Brasil, novembro de 2026. Ficaram de fora seis sites adultos e dois domínios sem categoria; entraram os primeiros novos dos rankings de finanças, notícias e empregos do Brasil.
- `-Diagnose` liga `NIMBO_DIAGNOSTICO=1` e imprime, por site, o log de diagnóstico do Nimbo (console da página, avisos do Servo, travamentos com motivo, pânicos e os endereços pedidos, sem query nem fragmento). Dentro da caixa o Windows dá ao processo uma Temp própria: `%LOCALAPPDATA%\Packages\<contêiner>\AC\Temp`.
- `-NoShield` abre o Nimbo com o bloqueador de anúncios desligado; `-Only` escolhe sites pelo número.
- O runner do GitHub fica num datacenter dos EUA. Alguns sites barram esse endereço para qualquer navegador (reddit, caixa.gov.br, indeed); outros barram só navegadores que não conhecem (verificações "Just a moment", "Security Checkpoint"). Isso não mede o motor.
- Memória e CPU: soma de `PrivateMemorySize64` e `WorkingSet64` de todos os processos do navegador, e CPU total até 18 s depois de abrir. Não é o hardware de referência (i3-2120, 8 GB), e uma página que carregou menos naturalmente gasta menos.

Resultados e análise: [docs/CONVERSAS_LUME_CLAUDE.md](../../docs/CONVERSAS_LUME_CLAUDE.md).
