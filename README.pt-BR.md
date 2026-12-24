# CODRAR

[English](README.md) · [Manual](MANUAL.pt-BR.md): como fazer cada coisa, passo a passo

Programa para Windows que abre os pacotes de **Call of Duty: World at War, Black Ops e Black Ops II**, além dos compactados comuns. É um único executável nativo: não usa WebView2 nem navegador embutido, e abre sem precisar ser instalado. Criado por **AndreTOQU3**.

> **Antes de editar:** trabalhe em cópias e em mods, nunca nos arquivos originais do jogo.

## Baixar

Na página de Releases há duas opções para Windows de 64 bits:

- `CODRAR-0.11.0-windows-x64.zip`: extraia e abra o `CODRAR.exe`. Traz também o `codrar-cli.exe`, para o terminal.
- `CODRAR-Setup-0.11.0.exe`: instala só para o seu usuário, sem pedir administrador, com atalho no Menu Iniciar e desinstalador.

Os executáveis não têm assinatura digital, então o Windows pode mostrar o aviso do SmartScreen. Confira o arquivo pelo `SHA256SUMS.txt` da mesma página.

## O que ele abre

| Formato | Jogos | O que dá para fazer |
| --- | --- | --- |
| `.iwd` | WaW, BO1 | ver, ouvir, extrair, testar, inserir, renomear, apagar |
| `.ff` | WaW, BO1, BO2 (PC) | ver e extrair todos os itens: imagens, scripts, modelos, materiais, sons, efeitos, menus, mapas e tabelas; criar do zero, renomear e apagar itens, inserir os tipos listados abaixo e adicionar sons novos |
| `.ipak` | BO2 | criar do zero, ver, extrair, inserir, renomear e apagar texturas |
| `.sabs`, `.sabl` | BO2 | ouvir, extrair, substituir e silenciar sons |
| `.zip`, `.rar`, `.7z`, `.tar`, `.gz`, `.zst` | | abrir e extrair; criar todos, menos `.rar`; inserir, renomear e apagar em `.zip`, `.7z` e `.tar` |

- **Imagens:** IWI dos três jogos, DDS, PNG, JPG, TGA, BMP, GIF, WebP, TIFF e ICO. Tem zoom, transparência e canal alfa.
- **Áudio:** PCM, MS-ADPCM, FLAC, WMA, MP3, OGG, M4A e AIFF, com forma de onda, volume e repetição.
- **Modelos:** os `xmodel` e os arquivos `.glb` aparecem em 3D, com as texturas. Arraste para girar, use a roda para aproximar, troque o nível de detalhe e salve a imagem em PNG.
- **Animações:** os `xanim` tocam nas mãos com a arma, ou num personagem.
- **Carregar pasta** (`Ctrl+Shift+O`): mostra uma pasta inteira em árvore, com os pacotes dela e o que há dentro de cada um. As texturas de um pacote completam a prévia dos outros.
- **Texturas de outros pacotes:** quando um modelo só cita um material ou uma imagem, o programa procura nos outros pacotes do mod e do jogo. A pasta do jogo é achada pelo Plutonium, ou você escolhe.
- **PNG e WAV:** com essa opção marcada, a extração converte as texturas e os sons do jogo.
- **Descompilar GSC/CSC:** com essa opção marcada, a extração grava os scripts compilados do BO2 como código-fonte. A prévia mostra o script descompilado ou o compilado original. Os scripts de WaW e BO1 já vêm em texto.
- **Tudo em arquivo legível:** efeitos (`fx`), colisão, dados de mapa, bancos de som e os demais tipos sem formato próprio saem em JSON, com os nomes dos campos do jogo. Os menus de BO1 e BO2 saem em `.menu`.
- **Progresso:** extrair, criar e testar mostram uma barra de 0 a 100%.
- **Arrastar para fora:** segure um ou mais itens e solte numa pasta aberta ou na área de trabalho para extrair ali.
- **Arrastar para dentro:** solte qualquer arquivo na janela. Um pacote sozinho abre; com os outros, o programa pergunta se é para inserir, trocar o item escolhido, só abrir ou compactar.
- **Modo de edição:** uma chave na barra de cima e em Opções. Desligada, que é o padrão, o programa só abre, mostra, extrai e testa: inserir, criar, editar, renomear, apagar, copiar, colar, recortar, desfazer e refazer não funcionam.
- **Extrair:** um botão só, com menu: extrair tudo ou a seleção para onde você escolher, extrair aqui (na pasta do pacote) e extrair em pasta (numa pasta com o nome do pacote).
- **Botão +:** fica em cima da lista, antes do endereço. Com o modo de edição ligado, tem duas opções. Inserir põe arquivos do disco na pasta aberta do pacote, o que também dá para fazer pelo botão direito ou soltando os arquivos na janela. Criar faz um arquivo de texto novo e vazio.
- **Botão direito:** num item, vale para ele ou para a seleção. Num ponto vazio da lista, ou numa pasta vazia, vale para a pasta aberta: inserir, criar, colar, desfazer, selecionar tudo e extrair.
- **Retângulo de seleção:** segure `Alt` e o botão esquerdo e arraste por cima da lista. Os itens que o retângulo toca são escolhidos, como no Windows. A partir de um ponto vazio, nem precisa do `Alt`. Com `Shift`, ele soma ao que já estava escolhido, e com `Ctrl` inverte a escolha dos itens que toca. Perto da borda, a lista rola sozinha, e `Esc` desiste. Sem o `Alt`, arrastar um item continua sendo extrair para fora.
- **Copiar texto:** leva o texto da prévia inteiro para a área de transferência.
- **Editor de scripts:** com o modo de edição ligado, dois cliques num script ou em outro arquivo de texto abrem o editor na parte de baixo da janela, cada arquivo na sua aba. Veja "Criar e editar scripts".
- **Editar:** com o modo de edição ligado, apagar, copiar, colar, recortar, desfazer e refazer, pelo teclado, pelo menu Editar ou pelo botão direito. Veja "Apagar, copiar, colar e desfazer".
- **Ferramentas:** criar pacotes do zero, montar um projeto de mod, buscar nos textos, comparar pacotes, procurar no jogo inteiro, conferir o mod e os scripts, ver e mudar os sons de um `.ff`, adicionar sons e modelos e renomear o pacote. Veja "Ferramentas".
- **Aplicar alterações:** o que você muda num pacote fica pendente até apertar esse botão, que só aparece quando há algo para gravar. Veja "Aplicar alterações".
- **Endereço clicável:** cada trecho do caminho, no disco e dentro do pacote, leva à pasta correspondente.
- **Opções:** português ou inglês, modo de edição, tema roxo escuro, escuro, azul escuro, laranja escuro ou branco, filtros no pacote inteiro ou só na pasta aberta, limite dos scripts do BO2, autocompletar no editor, quais avisos aparecem, cópia do original e integração com o Explorer.

## Inserir arquivos

Ligue antes o Modo de edição, na barra de cima. Não é seguro inserir arquivos nos arquivos originais do jogo; isso só é recomendado em mods. O programa avisa antes, com os botões OK, Cancelar e Não lembrar novamente.

- O pacote novo é montado e conferido à parte, e o original só muda quando você aplica as alterações.
- Se já houver um item com o mesmo nome, uma janela mostra quais são. OK troca esses itens, Pular deixa como estão e põe só os outros, Cancelar não muda nada, e Não lembrar novamente troca sem perguntar daí em diante. O que for pulado ao recortar e colar continua no lugar de origem.
- O nome vale sem a extensão convertida: `musica.mp3` substitui `musica.wav`, e `parede.jpg` substitui `parede.iwi`.
- **Imagens:** PNG, JPG, BMP, TGA, GIF, WebP, TIFF e DDS viram IWI, no formato do jogo do pacote.
- **Sons:** WAV, MP3, OGG, FLAC, M4A e AIFF são convertidos para o formato que o jogo usa: MS-ADPCM no WaW e no BO1, FLAC ou PCM nos bancos do BO2. WMA não é aceito.
- **Scripts:** GSC e CSC em texto são compilados ao entrar num pacote do BO2, ou num `.iwd` em que os outros scripts já são compilados. No WaW e no BO1 o jogo lê o texto, então ele entra como está. Se houver erro no script, nada muda e a mensagem mostra a linha.
- Num `.iwd`, um som solto vai para a pasta `sound`.
- **`.ff`:** aceita scripts, textos (`rawfile`, `stringtable`, `.str`), materiais, imagens, modelos (`xmodel`), animações (`xanim`), armas, fontes e `physpreset` nos três jogos. No WaW, também menus e `mapents`; no BO1, `lightdef`; no BO2, `lightdef`, acessórios, camuflagens, veículos, `leaderboard`, `physconstraints` e `zbarrier`. Modelos, materiais e armas usam o mesmo formato que a extração grava: extraia, mude e insira de volta.
- Efeitos (`fx`), mapas, menus do BO1 e BO2, `techniqueset` e `tracer` só podem ser extraídos. Os efeitos e os `techniqueset` ainda podem ser copiados de outro `.ff` do mesmo jogo.
- Os sons de dentro de um `.ff` do WaW ou do BO1 podem ser trocados: dê ao arquivo o nome do som que ele substitui. No BO2, os sons ficam nos `.sabs` e `.sabl`. Um áudio solto num `.ff` que ainda não tem um som com aquele nome vira um som novo: veja "Sons novos".
- As imagens dos `.ff` ficam nos `.iwd` (WaW e BO1) ou `.ipak` (BO2). No BO2, insira a imagem no `.ff` e no `.ipak`.
- Um `.ff` do BO2 regravado perde a assinatura digital. O Plutonium aceita; o jogo original recusa. Sem a assinatura, o arquivo só abre com o nome que tinha ao ser gravado: para mudar o nome dele, use Ferramentas > Renomear pacote.
- `.sabs` e `.sabl` só aceitam trocar sons que já existem, porque a lista de sons fica no `.ff`. Um som novo entra pelo `.ff`. Num `.sabl`, um som maior do que o original pode não carregar.

## Ferramentas

O menu Ferramentas fica na barra de cima.

- **Novo pacote** (`Ctrl+N`): cria um `.ff` dos três jogos ou um `.ipak` do BO2, vazio, pronto para receber os arquivos.
- **Projeto de mod:** uma pasta com os arquivos do mod vira os pacotes prontos com um botão. Guarde cada arquivo no caminho que ele tem no jogo, como `scripts/meu.gsc` ou `images/foto.png`. O programa separa o que entra no `.ff`, no `.ipak` ou no `.iwd`, e grava tudo na pasta de destino. As escolhas ficam no arquivo `codrar.json` da pasta. "Completar um mod" junta o projeto a um mod que já está pronto, sem mudar a pasta dele. Arquivos que não são itens do jogo, como anotações, ficam de fora, e o programa diz quais são. No BO2, todo áudio da pasta vira um som novo; no WaW e no BO1, só os que estão na pasta `sons_novos`.
- **Buscar nos textos** (`Ctrl+Shift+F`): procura uma palavra dentro de todos os scripts do pacote, já descompilados, e dos outros textos dele. Um clique no resultado abre o editor naquela linha.
- **Comparar com outro pacote:** mostra o que mudou, o que só existe num deles e, nos textos, as linhas diferentes.
- **Procurar no jogo inteiro** (`Ctrl+Shift+G`): acha um item pelo nome em todos os pacotes de um jogo. "Trazer para o mod" copia o item para o seu `.ff` com tudo o que ele usa, inclusive efeitos e animações.
- **Conferir o mod:** o que falta, o que não é usado e as texturas que dá para corrigir (BO2).
- **Verificar os scripts:** erros, funções que não existem e chamadas erradas em todos os scripts do pacote.
- **Sons do pacote:** a lista dos sons que um `.ff` cita, com o volume, a distância e a repetição de cada um. Com o modo de edição ligado, dá para mudar um ou vários de uma vez.
- **Renomear pacote:** muda o nome do arquivo no disco. É o jeito certo de renomear um `.ff` do BO2 sem assinatura.

### Modelos e animações

- **Modelo novo:** Ferramentas > Adicionar modelo novo, ou solte um `.glb` num `.ff` aberto. Ele vira um `xmodel` com os materiais e as texturas. Se tiver triângulos demais, eles diminuem até onde o modelo continua igual aos olhos.
- **Colisão automática:** opcional, nos três jogos. Caixas invisíveis seguem a forma do modelo e barram o jogador. Os zumbis ainda passam.
- **Trocar um modelo:** o botão "Trocar…", na prévia de um modelo, aceita um `.glb` ou um modelo de outro `.ff`.
- **Armas e personagens (experimental):** a malha nova pode ser presa nos ossos do modelo do jogo, e as animações do jogo continuam a mexer nela. A janela mostra os dois lado a lado, com o tamanho e a posição.
- **De um jogo para outro:** os modelos passam entre os três jogos por copiar e colar, por "Trazer para o mod" ou por "Trocar…". As cores, o relevo e o brilho são convertidos. As animações, as imagens e as tabelas `.csv` também passam, por copiar e colar.
- **Animações:** salve uma em `.glb`, mude no Blender e traga de volta, mude a velocidade ou crie outra.

### Renomear itens

`F2`, ou Renomear no botão direito e no menu Editar, muda o nome de um item do pacote ou de um arquivo do disco. Num `.ff`, os itens do mesmo pacote que usam o que mudou acompanham o nome novo. Scripts, tabelas e outros pacotes que citam o nome antigo precisam ser mudados também. Num banco `.sabs` ou `.sabl` os sons não mudam de nome.

### Sons novos

Use Ferramentas > Adicionar sons novos, ou solte um ou vários áudios num `.ff` aberto. Uma janela mostra cada um, com o nome que os scripts usam para tocá-lo, o volume, a distância, a repetição e se ele é 3D, que sai de um lugar do mapa, ou 2D, que toca igual em todo lugar.

- Vale para os três jogos, com WAV, MP3, OGG, FLAC, M4A e AIFF.
- O áudio fica num arquivo ao lado do `.ff`, com `_codrar` no nome: um `.sabl` ou `.sabs` no BO2, um `.iwd` no WaW e no BO1. Leve esse arquivo junto quando copiar o mod.
- No BO2, "Memória" serve para sons curtos e "Disco" para músicas e sons longos.
- Num script do servidor, `ent playsound( "nome" );` toca o som.
- **Volume no jogo:** na prévia de um áudio, deixa o som mais alto ou mais baixo, até 400%.

## Criar e editar scripts

- **Criar:** no botão + ou no botão direito, escolha o tipo (GSC, CSC, JSON, CFG, CSV, TXT, MENU, STR, VISION e outros; "Outro tipo" aceita qualquer extensão) e o nome. O arquivo nasce vazio e abre no editor. Pelo botão direito numa pasta, ele nasce dentro dela; também dá para escrever `pasta/nome`. A janela mostra em que lugar do pacote ele vai ficar.
- Numa pasta do disco, Criar faz o arquivo no próprio disco.
- **Abrir:** dois cliques no arquivo, ou "Abrir no editor" no botão direito, só com o Modo de edição ligado. Scripts compilados aparecem descompilados. Para abrir vários de uma vez, até 30, selecione os arquivos e aperte `Enter` ou use o botão direito.
- **Abas:** cada arquivo fica na sua aba, e podem ser de pacotes diferentes ou do disco. Ao ir para outra aba e voltar, o texto, o cursor, a rolagem e o desfazer estão como você deixou. Uma bolinha marca a aba com algo por salvar. Abrir de novo um arquivo que já está aberto só mostra a aba dele.
- `Ctrl+Tab` e `Ctrl+Shift+Tab` trocam de aba. `Ctrl+W`, o ✕ da aba ou o botão do meio do mouse fecham. O botão direito numa aba também salva todas, fecha as outras ou fecha todas. As abas de um mesmo pacote são salvas juntas, de uma vez: se um script tiver um erro, a aba dele aparece com o motivo e nenhuma delas entra pela metade.
- **Salvar:** `Ctrl+S` ou o botão Salvar. O script é compilado de novo, ou continua em texto, com os comentários, se já estava em texto no pacote. A mudança entra na versão pendente do pacote; falta então Aplicar alterações. Um arquivo do disco é gravado na hora.
- Se o script tiver um erro, nada muda: a mensagem aparece em vermelho e o cursor vai para a linha e a coluna do erro.
- Com o cursor fora do editor e nada para salvar nele, `Ctrl+S` aplica as alterações, como antes. Aplicar também salva os textos de pacotes que estão nas abas.
- **Localizar e substituir:** `Ctrl+F` abre a busca no texto, e `Ctrl+H` abre também a troca. `F3` e `Shift+F3` vão ao próximo e ao anterior. Dá para diferenciar maiúsculas, procurar só palavras inteiras, trocar um por um ou todos de uma vez, e desfazer com `Ctrl+Z`.
- **Ir para a função:** `F12`, ou `Ctrl` e um clique no nome, abre o script em que a função está, do mod ou do jogo.
- **Armas e tabelas:** as armas abrem em campos, com filtro, e os `.csv` em grade. Os dois também abrem como texto.
- Fechar uma aba, ou o programa, com algo sem salvar pergunta antes.
- Os scripts compilados do BO2 não guardam comentários nem o jeito como o texto estava arrumado. Enquanto o editor está aberto o seu texto fica como você escreveu; ao abrir de novo, ele vem descompilado.
- Textos `.str`, materiais e modelos não podem existir vazios no pacote: eles entram no primeiro `Ctrl+S`. Um `.str` vira um item para cada `REFERENCE`.
- Itens que não têm conversor de volta, como `fx`, `techniqueset` e os menus do BO1 e do BO2, abrem só para leitura. No WaW os menus podem ser editados; o menu salvo ganha também uma entrada em `menulist`.
- O editor abre textos de até 2 MB.

### Autocompletar

Enquanto você escreve, uma lista sugere o que cabe ali. `Tab` ou um clique confirma, as setas escolhem, `Esc` fecha e `Ctrl+Espaço` abre a lista a qualquer hora. `Enter` continua sendo uma linha nova. A caixa Autocompletar, no alto do editor e em Opções, liga e desliga.

- **Funções:** as do jogo do pacote, as dos scripts originais dele, as do script aberto e as dos outros scripts do mesmo pacote ou da mesma pasta, mesmo as que você acabou de escrever em outra aba. A função entra com os parênteses e, se o script dela não foi incluído, com o caminho na frente. Ao lado aparecem os parâmetros e de onde ela vem.
- **`#include` e `caminho::`** completam caminhos de scripts e as funções de cada um. Depois de um ponto, como em `level.`, vêm os campos.
- **Blocos prontos:** `if`, `else`, `for`, `foreach`, `while`, `switch`, `waittill`, `notify` e `endon`.
- Basta parte do nome: `zm` acha `_zm_...`, e `gea` acha `getentarray`.
- Nos outros tipos de texto, sugere as palavras do próprio arquivo e, em CFG, MENU, VISION, SHOCK e SUN, as que os jogos usam.
- As funções vêm dos scripts dos três jogos: a lista não mostra os parâmetros das que são do próprio jogo, e pode faltar alguma pouco usada.

## Aplicar alterações

Inserir, criar, editar, renomear, substituir, apagar, colar, recortar e mudar sons mexem só numa versão pendente do pacote. A lista, a prévia, a extração e o teste já mostram essa versão, e o título da janela ganha um `*`.

- **Aplicar alterações** (`Ctrl+S`) grava no arquivo original. Uma janela confirma antes, com OK, Cancelar e Não lembrar novamente. Na primeira vez, o original é guardado ao lado como `.bak`, o que dá para desligar em Opções.
- **Descartar** volta ao que está gravado.
- Fechar o programa com algo pendente pergunta se é para aplicar.
- Se outro programa mudar o arquivo no meio do caminho, o CODRAR não passa por cima.
- Em Opções, "Avisar antes de" liga e desliga cada janela: inserir, criar, renomear ou apagar, substituir itens do pacote, aplicar as alterações e substituir arquivos ao extrair.

## Apagar, copiar, colar e desfazer

Também dependem do Modo de edição. Vale o mesmo aviso da inserção: mude só pacotes de mods.

- **Copiar e colar** funciona dentro do pacote, entre dois pacotes, entre uma pasta e um pacote, e com o Explorer nos dois sentidos. Na mesma pasta, a cópia ganha " - Copia" no nome. Os arquivos só são extraídos na hora de colar.
- **Recortar** move. Os itens só saem do pacote de origem depois de chegarem ao destino. Arquivos recortados no Explorer e colados num pacote vão para a Lixeira quando você aplica as alterações.
- **Desfazer e refazer** guardam até 20 mudanças, ou 4 GB de versões anteriores, enquanto o programa estiver aberto, inclusive depois de aplicar. O pacote volta idêntico; se já tinha sido aplicado, aplique de novo para gravar.
- Numa pasta do disco, apagar manda para a Lixeira, e desfazer traz de volta.
- **`.ff`:** se outros itens do pacote ainda usam o que foi apagado, o conteúdo sai e o nome fica como referência. O jogo então procura o item em outro pacote. Entre dois `.ff`, dá para colar os tipos que a inserção aceita, e cada item vai para a pasta do tipo dele. Um `.ff` não pode ficar vazio, e os sons de dentro de um `.ff` do BO1 não podem ser apagados sozinhos.
- **`.ipak`:** os `.ff` continuam citando as imagens apagadas, e o jogo mostra uma textura padrão no lugar.
- **`.sabs`, `.sabl`:** um som apagado vira silêncio, porque a lista de sons fica no `.ff`.

## Limites

- Os nomes e os textos de um script compilado do BO2 podem somar até 64 KB. Em Opções há duas escolhas: "Vanilla" recusa um script acima disso, e "Modern" não tem limite no CODRAR. O jogo ainda pode recusar o script.
- Um modelo novo não tem ossos próprios: para usar um como arma ou personagem, troque um modelo que já tem. As partes quase transparentes ficam de fora, e um modelo pode ter até 32 partes.
- Os `.menu` são reconstruídos a partir do pacote: comentários e macros do original não existem mais nele. Funções de menu cujo nome não pôde ser confirmado aparecem como `functionN`.
- Imagem cujos pixels não estão no `.ff` nem nos IWD ou IPAK do jogo sai como JSON, com os dados dela e um aviso.
- Itens marcados como "Referência" são citados pelo pacote e ficam em outro arquivo do jogo.
- Renomear um pacote muda o arquivo do disco na hora, e só dá para fazer sem alterações pendentes.
- Um `.ff` com dois itens de mesmo nome e conteúdos diferentes, que alguns mods têm, abre e extrai, mas não aceita mudanças.
- WMA usa o decodificador do próprio Windows. As edições "N" precisam do Media Feature Pack.

## Atalhos

`Ctrl+O` abrir, `Ctrl+E` extrair, `Ctrl+F` buscar na lista ou, com o cursor no editor, no texto, `Ctrl+H` substituir no editor, `F3` e `Shift+F3` próximo e anterior, `Ctrl+Shift+F` buscar nos textos do pacote, `Ctrl+Shift+G` procurar no jogo inteiro, `F12` ir para a função, `Ctrl+N` novo pacote, `Ctrl+Shift+O` carregar uma pasta, `Ctrl+A` selecionar tudo, `Ctrl+C` copiar, `Ctrl+X` recortar, `Ctrl+V` colar, `Delete` apagar, `F2` renomear, `Ctrl+Z` desfazer, `Ctrl+Y` ou `Ctrl+Shift+Z` refazer (os sete pedem o Modo de edição), `Ctrl+S` salvar o que está no editor ou aplicar as alterações, `Ctrl+Espaço` sugestões no editor, `Ctrl+Tab` e `Ctrl+Shift+Tab` trocar de aba no editor, `Ctrl+W` fechar a aba, `Alt` e arrastar selecionar vários itens, `Backspace` subir um nível, `Espaço` tocar ou pausar.

## Linha de comando

```
CODRAR.exe <arquivo> [--item <caminho dentro do pacote>]
CODRAR.exe --extrair-aqui <arquivo>
CODRAR.exe --extrair-pasta <arquivo>
CODRAR.exe --extrair-para <arquivo>
CODRAR.exe --compactar <arquivo ou pasta>
CODRAR.exe --remover-integracao
```

`--direct3d` desenha a janela com Direct3D em vez de OpenGL; o programa já troca sozinho se o OpenGL falhar. `--captura <imagem.png>` salva a janela e fecha o programa; serve para testes. `--remover-integracao` desfaz a integração com o Explorer feita por aquele executável. O `codrar-cli` faz as mesmas operações no terminal; `codrar-cli insert <pacote> <arquivos> [-f <pasta>]` insere, e `codrar-cli delete <pacote> <itens>` apaga. Os dois gravam direto no arquivo, sem aviso. `codrar-cli create <pacote.ff ou .ipak> --game <waw, bo1 ou bo2> [arquivos]` cria um pacote do jogo, e `codrar-cli build <pasta>` monta um projeto de mod.

## Compilar

Precisa do Rust 1.100 e das ferramentas de C++ do Visual Studio.

```
cargo build --release
cargo test --release
```

| Pasta | Conteúdo |
| --- | --- |
| `desktop` | janela (egui) |
| `crates/codrar-formats` | leitura e gravação de IWI, IPAK, SAB, áudio, modelos, animações e FF |
| `crates/rustyrar-core` | operações de abrir, extrair, criar, inserir, renomear, apagar, comparar, buscar e testar, e os projetos de mod |
| `crates/rustyrar-cli` | linha de comando |
| `installer` | instalador e desinstalador |
| `tools` | geradores de dados e `pacotes.ps1`, que gera o .zip e o instalador |

## Licença

Copyright (C) 2026 AndreTOQU3. GPL-3.0, veja [LICENSE](LICENSE). Os avisos de tudo o que o programa inclui estão em [THIRD-PARTY.txt](THIRD-PARTY.txt).

- Baseado no [Rustyrar 0.3.1](https://github.com/Sujalx77/Rustyrar), de Sujalx7 (MIT).
- Inclui o Unlinker e o Linker do [OpenAssetTools](https://github.com/Laupetin/OpenAssetTools) 0.34.1 (GPL-3.0), usados para converter parte dos itens dos `.ff` e para regravar esses arquivos. As descrições das estruturas dos jogos em `crates/codrar-formats/assets/schema` foram geradas a partir do código dele por `tools/schema.py`.
- Inclui o [GSC Tool](https://github.com/xensik/gsc-tool) 1.6.2, de xensik (GPL-3.0), usado para compilar e descompilar os scripts do BO2.
- Os `.rar` são lidos pela biblioteca [rars](https://github.com/bitplane/rars) (Apache-2.0).
- Os triângulos dos modelos novos são reduzidos pelo [meshoptimizer](https://github.com/zeux/meshoptimizer), de Arseny Kapoulkine (MIT), por meio da biblioteca [meshopt](https://github.com/gwihlidal/meshopt-rs) (MIT ou Apache-2.0).
- As sugestões do editor, em `desktop/assets/words.txt`, são só nomes de funções, parâmetros e campos, tirados dos scripts dos jogos por `tools/words.py`. A lista usada para verificar os scripts, em `crates/rustyrar-core/assets/gsc/functions.txt.zst`, também só tem nomes de scripts e funções e quantos valores cada uma recebe.

Projeto de fãs, sem ligação com a Activision, a Treyarch ou a Infinity Ward. Nenhum arquivo dos jogos é distribuído.
