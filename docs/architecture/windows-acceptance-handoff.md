# Homologação prática do Nimbo — Codex / Skydive

Escopo: Windows x64, branch `dev`. Este roteiro não autoriza distribuição nem habilita navegação pública. Registrar o SHA exato do checkout e trabalhar sem criar branches extras.

## 1. Evidências existentes

- [HTTPS fixo](https://github.com/eron233/Nimbo/actions/runs/50852866497): HTTP 200, 577 bytes, sem renderização.
- [Pipeline de renderização separado](https://github.com/eron233/Nimbo/actions/runs/50860435760): aprovado em Windows/Linux com conteúdo sintético.
- [Janela nativa](https://github.com/eron233/Nimbo/actions/runs/50860824773): aprovada com pixels do subprocesso.
- [Transferência gráfica GDI](https://github.com/eron233/Nimbo/actions/runs/50861072433): aprovada.
- [AppContainer / auditoria WFP](https://github.com/eron233/Nimbo/actions/runs/50859224295): token e negação de arquivo comprovados; TCP inconclusivo, mesmo com auditoria de falha habilitada na VM descartável.
- [Novo ensaio de renderer AppContainer](https://github.com/eron233/Nimbo/actions/runs/50861469953): consultar resultado antes de registrar aprovação. Não equivale a IPC isolado de produção.

## 2. Preparação e teste prático

Usar checkout limpo e ferramentas MSVC x64 com Rust 1.85.1 instalado. Executar no desktop Windows interativo, como usuário normal, sem perfis, credenciais ou dados reais. Não alterar firewall, exceções de loopback, políticas de segurança ou permissões globais.

Na raiz:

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

1. Integrar o canal de pixels/HTML ao renderer efetivamente isolado. O ensaio de identidade com fixture embutida não prova o canal IPC dentro do sandbox.
2. Validar isolamento de rede e arquivos no processo real e limites de recursos, sem aceitar timeout sozinho como prova de negação.
3. Implementar navegação externa mediada pelo serviço de rede, URL/origem, resposta, cancelamento e erros, com validação de certificado e sem credenciais ou redirecionamentos automáticos durante a primeira etapa. Não utilizar o parser de fixtures como mecanismo de segurança.
4. Integrar motor HTML/CSS apropriado para conteúdo público, sem executar scripts ou recursos externos enquanto seus próprios controles não forem validados.
5. Depois dos gates anteriores, validar primeira página HTTPS estática sob isolamento, em ambiente descartável, e só então ampliar a compatibilidade e o conjunto de sites.
6. Homologar desempenho, acessibilidade e compatibilidade no hardware de referência antes de alegar prontidão de produto.

O agente de homologação deve registrar PASS / FAIL / BLOQUEADO por item, acompanhado de evidência. Não converter ausência de evidência em aprovação. Não abrir conteúdo arbitrário com o renderer experimental fora do sandbox. Nenhuma alteração de segurança está autorizada para fazer um teste passar.

## 4. Entrega

Atualizar README com evidência por SHA e abrir registro de regressões. A aprovação do script local é aprovação do laboratório, não do navegador público. O navegador completo, o instalador e os testes em equipamento físico permanecem pendentes.
