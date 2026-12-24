# YBY CAD: plano da primeira versão

**Ideia:** modelar puxando, como no Shapr3D, com tudo paramétrico e editável.

**Base:** SolidCraft, commit `6fc7c826` (22/12/2026), MIT ou Apache-2.0.

**Regra:** nos inspiramos no jeito de trabalhar e nas funções. Visual, ícones, textos e nome são próprios, tanto em relação ao Shapr3D quanto ao SolidCraft (a licença de marca deles não permite usar nome, logo e ícones em outro programa).

**O que o dono do projeto definiu (23/12/2026):**

- Modelar: selecionar e puxar, com a ferramenta certa aparecendo sozinha.
- Paramétrico: ter histórico e variáveis, com a modelagem direta como ponto forte.
- Tela: muito limpa, feita para caneta e toque.
- Ferramentas: menos opções, mais fáceis de aprender.
- Plataformas: primeiro instalar e rodar no PC, depois funcionar em tablet Android.

## 1. O jeito de usar

A seleção escolhe a ferramenta. No manual do Shapr3D:

| Você seleciona | O que fica ativo | No YBY CAD |
|---|---|---|
| Face plana | Offset Face | Puxar face (Creative Mode) |
| Perfil de esboço | Extrude | Puxar perfil (Creative Mode) |
| Aresta | Arrastar para fora arredonda, para dentro chanfra | Igual (Creative Mode). Na vista padrão, atravessar a aresta: para cima ou direita arredonda, para baixo ou esquerda chanfra |
| Corpo | Mover/Girar | Clicar de novo na face selecionada pega o corpo e mostra as setas de mover e girar. Soltar a seta aplica |
| Linha ou curva de esboço | Modo esboço | Clicar de novo na linha selecionada abre o esboço dela |
| Perfil + eixo | Revolve | Com Shift ou Ctrl no segundo clique, abre o Revolve com os dois já escolhidos |
| Linha + face | Girar em torno do eixo | Com Shift ou Ctrl no segundo clique, um anel gira a face em torno da linha. O eixo fica gravado como posição fixa: não acompanha a linha se ela mudar depois |
| Duas faces de corpos diferentes | Align e Replace Face | São os dois primeiros botões da barra que aparece sobre a seleção |

Outras regras do Shapr3D a adotar:

- Clicar no vazio conclui a operação, sem botão OK. Feito (`finish_on_empty_click`): se faltar escolher algo, a janela continua aberta.
- As medidas aparecem no próprio modelo. Um cartão com mais opções só abre se a pessoa quiser.
- Uma variável pode ser criada direto no campo de medida. A base já faz: ao digitar um nome que não existe, aparece o botão de criar.
- O histórico permite editar, suprimir, renomear e voltar a um ponto anterior.

**Diferencial do YBY CAD:** puxar de novo a mesma face edita o passo que já existe, em vez de criar outro.

## 2. Ferramentas

A equivalência foi feita pela lista de comandos do SolidCraft. Falta testar cada uma no programa.

| Shapr3D | Comando na base | Situação |
|---|---|---|
| Extrude | `solid.extrude` | Existe |
| Offset Face | `solid.offset_face`, `solid.press_pull` | Existe |
| Fillet / Chamfer | `solid.fillet`, `solid.chamfer` | Existe |
| Shell | `solid.shell` | Existe |
| Revolve / Sweep / Loft | `solid.revolve`, `solid.sweep`, `solid.loft` | Existe |
| Union / Subtract / Intersect | `solid.combine` | Existe. Separar em 3 botões |
| Split Body | `solid.split_body` | Existe |
| Replace Face | `solid.replace_face` | Existe |
| Wrap & Emboss | `solid.emboss` | Existe |
| Thread | `solid.thread` | Existe |
| Primitivas | `solid.box`, `sphere`, `cone`, `cylinder`, `pipe` | Existe |
| Move/Rotate, Scale, Align, Mirror | `solid.move`, `scale`, `align`, `mirror` | Existe |
| Pattern | `solid.pattern.rectangular`, `circular`, `path` | Existe |
| Planos e eixos | `construct.plane.*`, `construct.axis.*` | Existe |
| Esboço e restrições | `sketch.*` | Existe |
| Variáveis e expressões | `parameters.*` | Existe |
| Histórico | `timeline.*` | Existe |
| Isolate, Section View, Measure | `browser.isolate`, `inspect.section`, `inspect.measure` | Existe |
| Intersection Curve | `sketch.intersection_curve` | Parecido. Conferir |
| Project as Edge | `sketch.project_to_surface`, `solid.split_face` | Parecido. Conferir |
| Bridge Curve | `sketch.blend_curve` | Parecido. Conferir |
| Fill (beta) | `surface.patch` | Parecido. Conferir |

Fora da primeira versão: nuvem, colaboração, realidade aumentada, render por IA e versão para iPad. O tablet Android vem depois da versão de PC (etapa 8).

## 3. Creative Mode

É o PR 20140 do SolidCraft, retirado depois no PR 29834. Está neste repositório na etiqueta local `creative-mode-original`.

- 28 arquivos, cerca de 1.760 linhas.
- Contra a versão atual, 24 arquivos encaixam sozinhos e 4 têm conflito, em 7 trechos: `canvas.rs` (3), `dialogs_move.rs` (2), `drag_extrude.rs` (1) e `lib.rs` (1), todos em `crates/ui-egui/src/`.
- Encaixar o texto não garante que compila. Isso só se confirma compilando e rodando os testes `creative_`.

## 4. Etapas

1. Instalar Rust e o Build Tools, e compilar a base sem mudanças.
2. Reaplicar o Creative Mode, resolver os 7 trechos e rodar os testes.
3. Deixar o modo sempre ligado e simplificar a tela. Feito no código em `crates/ui-egui/src/yby.rs`: 4 abas (Modelo, Inserir, Inspecionar, Vista), barra de cima sem os botões de links e Combinar no painel Modificar. As outras abas continuam disponíveis no menu da faixa.
4. Puxar de novo a mesma face edita o passo existente. Feito em `crates/ui-egui/src/drag_extrude.rs` (`Repull`): passar do começo troca Unir por Cortar, voltar ao começo apaga o passo, e distância escrita como fórmula é mantida. O primeiro puxão numa caixa ainda cria um passo, em vez de mudar a caixa.
5. Completar a tabela da seção 1. Feito em `crates/ui-egui/src/auto_tool.rs`. O primeiro clique continua sendo da face ou da linha, e o segundo pega o corpo ou o esboço, para não atrapalhar o puxar. Falta para a etapa 8: com a caneta, o segundo toque na face ainda desmarca, e quem pega o corpo é o toque duplo.
6. Nome, logo e ícones próprios (ver `ATTRIBUTION.md`) e tela limpa, opção A, escolhida em 23/12/2026. Feito em `crates/ui-egui/src/yby.rs` (`SCREEN` 2): ferramentas numa linha de abas que abrem ao tocar e fecham ao tocar fora, Navegador com o histórico dentro e um botão na barra de cima, controles 15% maiores e o laranja do logo. Peça pequena na tela: o meio da face puxa a face, e não a aresta (`small_face` em `drag_fillet.rs`).
7. Gerar o instalador para Windows. Na primeira abertura, o teste da placa de vídeo pode passar do limite de 6 s e o programa abre lento, sem a placa: aumentar esse limite (`TIMEOUT` em `apps/solidcraft/src/gpu_probe.rs`).
8. Tablet Android, em duas partes:
   - 8a. Abrir a versão de navegador da base no tablet, para medir toque, caneta, memória e velocidade.
   - 8b. Fazer o aplicativo instalável (APK). A base não tem versão Android pronta. A biblioteca de janelas (`vendor/egui/crates/eframe`) já prevê Android, e `docs/input-sources.md` explica como acrescentar a caneta.
