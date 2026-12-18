<p align="center">
  <img src="docs/images/icon.png" width="96" alt="Ícone do editStudio">
</p>
<h1 align="center">editStudio</h1>
<p align="center"><b>Aponte na tela. Seu agente de IA acerta de primeira.</b></p>
<p align="center">O agente tira print da interface que acabou de construir, você marca o que quer mudar (clica, faz caixas, desenha, arrasta blocos para o lugar certo)<br>e ele recebe notas numeradas com coordenadas exatas em pixels, uma imagem anotada e recortes de cada ponto.</p>

<p align="center">
  <a href="LICENSE"><img alt="Licença MIT" src="https://img.shields.io/badge/licen%C3%A7a-MIT-7c6cff"></a>
  <img alt="Windows" src="https://img.shields.io/badge/Windows-10%20%C2%B7%2011-7c6cff">
  <img alt="Feito com Rust e Tauri" src="https://img.shields.io/badge/feito%20com-Rust%20%C2%B7%20Tauri-7c6cff">
  <img alt="Roda localmente" src="https://img.shields.io/badge/roda-100%25%20local-7c6cff">
</p>

<p align="center">
  <a href="#instalação">Instalação</a> ·
  <a href="#como-funciona-uma-rodada">Como funciona</a> ·
  <a href="#recursos">Recursos</a> ·
  <a href="#o-que-o-agente-recebe">O que o agente recebe</a> ·
  <a href="#outros-agentes-mcp">MCP</a> ·
  <a href="docs/AGENT-CLI.md">Referência da CLI</a>
</p>
<p align="center"><a href="README.md">English</a> · <b>Português (Brasil)</b></p>

<p align="center">
  <img src="docs/images/round.gif" width="960" alt="Uma rodada de revisão no editStudio: uma caixa no card de churn com comentário, um ponto no botão Export, um círculo desenhado no pico do gráfico, o filtro de data arrastado para perto do título, Finish & send to AI, e a rodada seguinte comparada com um slider de antes/depois">
</p>
<p align="center"><sub>↑ O agente abre uma revisão do dashboard que construiu → você marca com caixa, ponto, círculo e arrasta blocos → <b>Finish & send to AI</b> → o agente corrige e traz de volta → você compara o antes e o depois</sub></p>

## Por quê

"Move o botão da direita um pouco pra esquerda." "Aquele card, o segundo, deixa vermelho." Com um agente de IA você sabe exatamente o que quer, mas gasta parágrafos descrevendo **onde** e **quanto**, e ele ainda mexe na coisa errada.

O editStudio coloca o feedback em cima do próprio print. Cada nota tem número e lugar, o agente espera enquanto você revisa, e suas notas voltam como dados que ele consegue usar, não como um texto que ele precisa adivinhar.

|                            | Descrevendo no chat                      | Com o editStudio                                              |
| -------------------------- | ---------------------------------------- | ------------------------------------------------------------- |
| **Apontar algo**           | "o botão perto do canto superior direito" | Um clique: coordenadas exatas e um recorte                    |
| **Mudar o layout**         | "move um pouco pra esquerda, uns 20% maior" | Arraste e redimensione o bloco; os dois retângulos ficam registrados |
| **Várias mudanças de uma vez** | Uma mensagem enorme, algo se perde   | Notas numeradas, cada uma presa ao seu lugar na imagem        |
| **Celular e desktop**      | Dois prints colados na mão               | Uma URL capturada em cada aparelho, uma página para cada      |
| **Funcionou?**             | Comparar os prints no olho               | Slider de antes/depois contra a rodada que você revisou       |
| **Entregar ao agente**     | Colar a imagem e digitar                 | O agente abre a revisão e recebe as notas quando você termina |

## Como funciona uma rodada

```text
agente: editstudio new review --page home=http://localhost:5173 --devices mobile,desktop
agente: editstudio review review --output round-1     ← abre a janela e espera
  você: marca as páginas, clica em "Finish & send to AI"
agente: lê round-1/feedback.json e muda o código
agente: editstudio recapture review                   ← mesmas URLs, mesmos aparelhos: próxima rodada
```

A [skill do agente](skills/editstudio/SKILL.md) ensina o Claude Code, o Codex e o Antigravity (ou qualquer agente que rode comandos no terminal) a fazer isso sozinho. Você diz *"me deixa revisar o dashboard antes de entregar"*; o agente captura, abre a revisão e aplica o que você marcou.

## Recursos

### Marque o que quer mudar

| Ferramenta | Tecla | Para quê |
| --- | --- | --- |
| **Select region** | `V` | Passe o mouse para ver o que o editStudio detectou embaixo do cursor, use a roda para aumentar ou diminuir a seleção, clique para comentar. Em qualquer imagem, a seleção inteligente acha o objeto sob o cursor (MobileSAM, na sua máquina). |
| **Point** | `P` | Um pixel exato: "este ícone". |
| **Box** | `B` | Qualquer área que você arrastar. |
| **Arrow** | `A` | "Daqui para lá". |
| **Draw** | `D` | Circule a coisa, à mão livre. |
| **Move block** | `M` | Arraste ou redimensione uma parte da página até onde ela deveria estar. O próprio movimento é o pedido, com os dois retângulos no feedback. |
| **Hide** | `H` | Arraste sobre dados privados (e-mails, chaves, nomes de clientes) para pixelar de vez. O agente nunca vê o que estava ali, só que foi escondido de propósito. |

<p align="center">
  <img src="docs/images/review.png" width="860" alt="A janela de revisão do editStudio: print de um dashboard com seis notas numeradas (regiões, um ponto, um desenho, uma seta e um bloco movido), as páginas da revisão à esquerda e as notas à direita">
</p>

Uma nota pode levar uma imagem própria (anexe ou cole): uma referência, um mockup, "deixa parecido com isso". Tem também notas da página, notas da revisão inteira, cor e espessura da caneta nos desenhos, zoom (`Ctrl +`/`-`/`1`), desfazer e refazer e uma paleta de comandos (`Ctrl+K`). As notas nunca são desenhadas no print: o agente recebe o original limpo, uma cópia anotada e um recorte por nota.

### Páginas web, do jeito que o usuário vê

O agente pode capturar uma página pela URL em vez de um arquivo de print. A página vem inteira, mesmo as muito compridas, no Firefox ou em qualquer navegador Chromium (Edge, Chrome, Brave, Helium), dando preferência ao seu navegador padrão.

- `--devices mobile,tablet,desktop` captura a mesma URL em cada tela, uma página para cada.
- `--theme light|dark` escolhe o tema de cores.
- `--do click:#menu --do wait:300` abre um menu ou um diálogo antes (mouse de verdade, então estados de hover também aparecem).
- `editstudio login <url>` faz login uma vez, no perfil de navegador do próprio editStudio, para páginas que pedem conta. O perfil do seu navegador do dia a dia nunca é tocado.
- `recapture` captura todas as páginas de novo, do mesmo jeito, para a próxima rodada.

<p align="center">
  <img src="docs/images/responsive.png" width="860" alt="A versão mobile do mesmo dashboard na janela de revisão, com notas dizendo que o menu sumiu e que os cards passam da tela">
</p>

### Antes e depois

Quando o agente traz uma página de volta na rodada seguinte, a versão que você revisou fica junto. Compare **lado a lado** ou com um **slider** e confira se o que você pediu foi o que mudou.

<p align="center">
  <img src="docs/images/compare.png" width="860" alt="Slider de antes e depois: o gráfico laranja antigo à esquerda, o roxo novo à direita, churn agora em vermelho">
</p>

### Opções lado a lado

Peça ao agente duas ou três versões de uma tela e ele monta cada uma e abre todas como opções de uma escolha (`--choice "Layout do cabeçalho"`). Você compara lado a lado, escolhe uma, ou deixa uma nota numa delas dizendo por que nenhuma serve. O agente fica com a escolhida e descarta as outras.

### Sprite sheets e GIFs

Arte de jogo também: uma sprite sheet (com os quadros encontrados sozinhos, ou `--grid 96x96`) ou um GIF animado abre num player. Navegue pelos quadros com `J` `K` `L`, como num editor de vídeo, e anote o quadro que está errado. O feedback diz qual animação e qual quadro.

<p align="center">
  <img src="docs/images/sprite-player.png" width="860" alt="O player de sprites no quadro 5 de 8 de um slime pulando, com uma nota nesse quadro">
</p>

### E mais

| | |
| --- | --- |
| **Apps e telas** | `editstudio capture --window "Meu App"` ou `--monitor` para apps desktop; `editstudio windows` lista o que dá para capturar. |
| **Rodadas, não arquivos** | Um projeto guarda até 64 páginas com as notas. Feche a janela e continue depois com `editstudio open`. |
| **Com o texto junto** | Cada área marcada leva também o texto que está nela, lido offline pelo OCR do próprio Windows, então o agente acha "Churn 2.3%" no código em vez de adivinhar. |
| **Local** | Captura, detecção, seleção inteligente, leitura de texto e a revisão rodam na sua máquina. Nada é enviado para fora. |
| **Feito para agentes** | Todo comando imprime um único objeto JSON, com códigos de erro e de saída estáveis; `editstudio doctor` confere a instalação. |

## O que o agente recebe

Quando você termina, o agente recebe uma pasta: o `feedback.json` e, para cada página, o original, a imagem anotada abaixo e um recorte por nota.

<p align="center">
  <img src="docs/images/agent-view.png" width="860" alt="A imagem anotada que o agente recebe: caixas numeradas, um desenho, uma seta, um ponto e um bloco movido no dashboard">
</p>

```jsonc
{
  "format": "editstudio-feedback",
  "title": "Acme dashboard",
  "notes": ["Keep the light theme; dark mode comes later."],
  "pages": [{
    "id": "home-desktop",
    "images": { "original": "pages/home-desktop/original.png", "annotated": "pages/home-desktop/annotated.png" },
    "context": { "url": "http://localhost:5173/", "viewport": { "w": 1440, "h": 900 }, "device": "desktop" },
    "items": [
      { "n": 1, "kind": "region", "rect": { "x": 838, "y": 86, "w": 277, "h": 98 },
        "comment": "Churn going up is bad news: show this delta in red, not green.",
        "crop": "pages/home-desktop/items/1.png", "screenText": "Churn\n2.3%\n+0.4%" },
      { "n": 6, "kind": "move", "from": { "x": 1077, "y": 27, "w": 126, "h": 36 }, "to": { "x": 380, "y": 30, "w": 126, "h": 36 },
        "comment": "Move the date filter next to the title." }
    ]
  }]
}
```

As coordenadas são pixels da imagem da página; páginas web também levam a URL e o aparelho em que foram capturadas. O formato completo está em [docs/FEEDBACK.md](docs/FEEDBACK.md).

## Instalação

Windows 10 ou 11.

**Uma linha no PowerShell (recomendado).**

```powershell
irm https://github.com/rogeriojunior31/editStudio/releases/latest/download/install.ps1 | iex
```

Ela baixa o instalador mais recente, confere o SHA-256 e instala sem perguntas, como descrito abaixo; o `editstudio` já funciona naquele terminal. Para escolher versão ou pasta, defina antes `$env:EDITSTUDIO_VERSION` ou `$env:EDITSTUDIO_DIR`. Como todo script baixado da web, dá para [ler antes](scripts/get.ps1).

**Instalador.** Baixe `editStudio-<versão>-windows-x64-setup.exe` em [Releases](../../releases/latest) e execute. Não precisa de administrador. Ele instala o app de revisão e o comando `editstudio` para o seu usuário, coloca o comando no PATH, instala a skill do agente para Claude Code, Codex e Antigravity, adiciona o [servidor MCP](#outros-agentes-mcp) aos outros agentes que você tem instalados e adiciona o editStudio ao menu Iniciar. Para desinstalar, vá em *Configurações → Aplicativos*, o que desfaz tudo isso. Depois, num terminal novo: `editstudio doctor`.

Os executáveis **ainda não são assinados**: a assinatura pela SignPath Foundation foi pedida e ainda não está ativa (veja a [política de assinatura](#política-de-assinatura-de-código)). Até lá, o SmartScreen do Windows pode avisar na primeira vez (*Mais informações → Executar assim mesmo*). O arquivo `.sha256` ao lado de cada download serve para conferir, e a instalação de uma linha confere por você.

**Scoop.**

```powershell
scoop bucket add editstudio https://github.com/rogeriojunior31/editStudio
scoop install editstudio
```

Para atualizar: `scoop update editstudio`. A skill do agente também é instalada; o PATH fica por conta do atalho do próprio Scoop.

**Cargo.** Compila do código, precisa do Rust:

```powershell
cargo install editstudio editstudio-app
editstudio setup --no-path
```

`editstudio-app` é a janela de revisão; ela fica ao lado do `editstudio` na pasta bin do Cargo, onde o comando a encontra. O `setup` instala a skill do agente.

**Portátil.** `editStudio-<versão>-windows-x64.zip` tem os mesmos arquivos: descompacte e rode `powershell -ExecutionPolicy Bypass -File install.ps1`, ou deixe a pasta onde quiser e rode `editstudio setup` de dentro dela.

**Pelo código-fonte**, com [Rust](https://rustup.rs) e [Node.js](https://nodejs.org), num clone deste repositório:

```powershell
scripts\install.ps1
```

Isso instala:
- o comando `editstudio`;
- o app de revisão ao lado dele;
- a skill do agente para o Claude Code (`~/.claude/skills/editstudio`) e, na pasta do padrão [Agent Skills](https://agentskills.io) `~/.agents/skills`, que o Codex e o Antigravity (CLI e app desktop) leem, quando um deles está instalado.

> **Codex:** desde a 0.176 o Codex mostra ao modelo só o nome das skills, então raramente usa uma sozinho. O `editstudio setup` pergunta se pode mostrar as descrições (`omit_skill_descriptions = false` em `[features]` no `~/.codex/config.toml`; vale para todas as suas skills). Rode `editstudio setup --codex-skill-descriptions` para fazer sem perguntar, ou cite `$editstudio` no pedido.

Depois roda `editstudio doctor` para conferir tudo. Para outro agente, use o [servidor MCP](#outros-agentes-mcp), copie `skills/editstudio` para onde ele procura skills, ou aponte para [docs/AGENT-CLI.md](docs/AGENT-CLI.md).

Ou deixe o agente instalar. Cole isto no Claude Code, no Codex ou em qualquer agente com terminal:

```text
Instale o editStudio a partir deste repositório: rode scripts\install.ps1, depois `editstudio doctor`,
e me diga se falta alguma coisa. Quando funcionar, abra uma revisão da home do nosso app
no celular e no desktop para eu marcar.
```

### Depois de instalar

Não há nada para configurar à mão. São cinco conferências, a maioria uma vez só:

1. **Abra um terminal novo** para ele ver o PATH novo e rode `editstudio doctor`. Ele deve mostrar `"ok": true`; o que faltar aparece em `problems`, com o que fazer.
2. **Reinicie seus agentes** (Claude Code, Codex, Antigravity, Cursor...). Eles leem skills e servidores MCP ao iniciar, então um que já estava aberto ainda não conhece o editStudio.
3. **Quem usa Codex:** o instalador não consegue fazer a pergunta da nota acima, então rode `editstudio setup --codex-skill-descriptions` uma vez. Sem isso, o Codex só usa o editStudio quando você escreve `$editstudio`.
4. **Instalou um agente depois?** Rode `editstudio setup` de novo: ele adiciona a skill e o servidor MCP ao novo e deixa o resto como estava.
5. **Teste.** Peça ao seu agente algo como *"abra uma revisão no editStudio da página inicial no celular e no desktop"*. Na primeira vez que a janela de revisão abre, ela baixa o modelo da seleção inteligente (cerca de 45 MB); o resto funciona enquanto isso. Se o SmartScreen avisar na primeira execução, veja a nota em [Instalação](#instalação).

### Atualizar

O `editstudio update` descobre como o editStudio foi instalado e atualiza do mesmo jeito: pelo instalador ou pelo zip portátil (baixa a versão nova e confere o SHA-256), pelo Scoop (`scoop update editstudio`) ou pelo Cargo (`cargo install editstudio --locked`). Os arquivos novos entram assim que todas as janelas e comandos do editStudio fecham; o log fica em `%TEMP%\editstudio-update.log`. Uma cópia compilada de um clone mostra o comando em vez disso (`git pull` e depois `scripts\install.ps1`). `editstudio update --check` só diz se saiu versão nova, o `editstudio doctor` lista isso em `problems` e a janela de revisão oferece na barra de status. Defina `EDITSTUDIO_NO_UPDATE_CHECK=1` para nunca consultar o GitHub.

## Outros agentes (MCP)

Agentes que usam ferramentas [MCP](https://modelcontextprotocol.io) em vez de um terminal fazem as mesmas rodadas com `editstudio mcp`, um servidor que já vem no comando, então não há nada a mais para instalar. As ferramentas:

| Ferramenta | O que faz |
| --- | --- |
| `start_review` | Recebe páginas web (em vários dispositivos, no tema claro ou escuro) ou arquivos de print e abre a janela de revisão. |
| `wait_for_feedback` | Espera a pessoa em chamadas curtas, que ficam abaixo do limite de tempo das ferramentas. Quando ela termina, devolve o feedback com os prints anotados e os close-ups como imagens que o modelo vê. |
| `next_round` | Recarrega as páginas que vieram de URLs (todas, ou só as que a mudança afetou), ou troca por prints novos, e abre a próxima rodada na mesma janela, com comparação antes/depois. |
| `read_feedback`, `capture_screenshot`, `list_windows`, `check_setup` | Lê uma rodada anterior, tira print de uma janela ou monitor, lista o que dá para capturar, confere a instalação. |

Enquanto o servidor roda, a janela mostra o agente como esperando, inclusive entre as chamadas. Se o cliente fechar, a janela mostra o agente como desconectado, e o trabalho da pessoa continua salvo.

O `editstudio setup` (que o instalador, o Scoop e a instalação de uma linha executam) adiciona o servidor sozinho nos clientes instalados para o seu usuário: Claude Desktop, VS Code (e Insiders), Cursor, Windsurf, Codex, Cline, Roo Code e Kilo Code (no VS Code, Cursor, Windsurf ou VSCodium), Antigravity, Qwen Code, Kiro, Amazon Q, LM Studio e Amp. Ele só mexe na entrada `editstudio`, mantém todo o resto do arquivo, não toca numa entrada `editstudio` que rode outra coisa, e `editstudio setup --remove` tira a entrada de novo. Depois, reinicie o cliente; o `editstudio doctor` lista onde ele está registrado, e `--no-mcp` pula essa etapa.

Para adicionar à mão:

| Cliente | Configuração |
| --- | --- |
| Claude Code | `claude mcp add editstudio -- editstudio mcp` (ou use a skill que o instalador adiciona) |
| Claude Desktop | `%APPDATA%\Claude\claude_desktop_config.json`: `"mcpServers": { "editstudio": { "command": "editstudio", "args": ["mcp"] } }` |
| Cursor | `~/.cursor/mcp.json`: a mesma entrada `mcpServers` |
| VS Code | `%APPDATA%\Code\User\mcp.json`, ou `.vscode/mcp.json` num projeto: `"servers": { "editstudio": { "type": "stdio", "command": "editstudio", "args": ["mcp"] } }` |
| Codex | `~/.codex/config.toml`: `[mcp_servers.editstudio]` com `command = "editstudio"` e `args = ["mcp"]` |

Se o cliente não encontrar o `editstudio`, reinicie-o depois de instalar para ele ver o PATH novo, ou informe o caminho completo do `editstudio.exe`.

## Para desenvolvedores

| Caminho | O que é |
| --- | --- |
| [`crates/editstudio-core`](crates/editstudio-core) | O motor, sem interface: detecção de regiões, notas, movimentos de layout, páginas, projetos, exportação do feedback, sprite sheets |
| [`crates/editstudio-cli`](crates/editstudio-cli) | O comando `editstudio` que os agentes rodam, e a captura web via CDP e WebDriver BiDi |
| [`crates/editstudio-segment`](crates/editstudio-segment) | Seleção inteligente: MobileSAM rodando localmente com ONNX Runtime (baixado no primeiro uso) |
| [`crates/editstudio-ocr`](crates/editstudio-ocr) | O texto das áreas marcadas, lido pelo OCR offline do próprio Windows |
| [`app`](app) | O app de revisão: Tauri 2, React e TypeScript |
| [`skills/editstudio`](skills/editstudio) | A skill do agente que conduz as rodadas de revisão |

Vai construir outra interface de revisão? Siga [docs/UI-PROTOCOL.md](docs/UI-PROTOCOL.md).

```sh
cargo fmt --all             # formatação (a CI confere, rustfmt.toml)
cargo test --workspace      # motor, CLI (os testes web rodam quando há um navegador) e backend do app
cd app && npm run dev:app
scripts\package.ps1         # o instalador e o zip portátil, em dist\
```

Enviar uma tag como `v0.2.0` (a versão do `Cargo.toml`) compila o instalador e o zip no GitHub Actions, publica o release e, com um secret `CARGO_REGISTRY_TOKEN`, os crates. Faça commit do `bucket\editstudio.json` que o `package.ps1` atualiza para o Scoop ver a nova versão.

## Política de assinatura de código

> **Situação:** ainda não assinado. O projeto pediu a assinatura à SignPath Foundation; até ser aprovado, as releases saem sem assinatura. Quando a assinatura estiver ativa, toda release a partir daí é assinada como descrito abaixo.

Assinatura de código gratuita fornecida pela [SignPath.io](https://about.signpath.io), certificado da [SignPath Foundation](https://signpath.org).

- **O que será assinado:** só os arquivos da release para Windows (`editstudio.exe`, `editstudio-app.exe`, o instalador e os programas do zip portátil), gerados pelo [workflow de release](.github/workflows/release.yml) deste repositório a partir de um commit com tag deste repositório. Nada gerado em outro lugar será assinado.
- **Quem faz commits e revisa:** os [mantenedores](https://github.com/rogeriojunior31/editStudio/graphs/contributors) deste repositório. Toda mudança de outra pessoa é revisada por um mantenedor antes de entrar.
- **Quem aprova:** o dono do repositório aprova cada pedido de assinatura de uma release.
- **Contas:** todos com acesso de escrita usam autenticação em duas etapas no GitHub.

### Privacidade

O editStudio não envia nada sobre você, suas capturas ou seu feedback para lugar nenhum: as revisões ficam no seu computador, onde o seu agente as lê. Ele só se conecta à rede para:

- consultar as [releases deste repositório](https://github.com/rogeriojunior31/editStudio/releases) em busca de versão nova (`editstudio update`, `doctor` e a janela de revisão; defina `EDITSTUDIO_NO_UPDATE_CHECK=1` para desligar), e baixá-la quando você pede para atualizar;
- baixar o modelo da seleção inteligente (cerca de 45 MB) do [Hugging Face](https://huggingface.co/Acly/MobileSAM) na primeira vez que a janela de revisão abre;
- carregar as páginas web que você ou o seu agente pedem para capturar (`capture --url`, `new`/`add` com uma URL).

## Créditos

O editStudio foi inspirado no [EditHere](https://github.com/Inginnng/EditHere), de Inginnng. O editStudio é um projeto independente, sem vínculo com o EditHere nem endosso dele.

A seleção inteligente usa o [MobileSAM](https://github.com/ChaoningZhang/MobileSAM) (Apache-2.0), exportado para ONNX por [Acly](https://huggingface.co/Acly/MobileSAM) (MIT), baseado no Segment Anything da Meta AI. Veja o [NOTICE](NOTICE).

## Licença

[MIT](LICENSE)
