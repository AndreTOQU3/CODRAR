# CODRAR

[English](README.md)

Programa para Windows que abre os pacotes de **Call of Duty: World at War, Black Ops e Black Ops II**, além dos compactados comuns. É um único executável nativo: não usa WebView2 nem navegador embutido, e abre sem precisar ser instalado. Criado por **AndreTOQU3**.

> **Antes de editar:** a edição de pacotes foi testada em cópias, conferindo o arquivo gravado, e ainda não dentro dos jogos. Trabalhe em cópias e em mods, nunca nos arquivos originais do jogo.

## Baixar

Na página de Releases há duas opções para Windows de 64 bits:

- `CODRAR-0.10.2-windows-x64.zip`: extraia e abra o `CODRAR.exe`. Traz também o `codrar-cli.exe`, para o terminal.
- `CODRAR-Setup-0.10.2.exe`: instala só para o seu usuário, sem pedir administrador, com atalho no Menu Iniciar e desinstalador.

Os executáveis não têm assinatura digital, então o Windows pode mostrar o aviso do SmartScreen. Confira o arquivo pelo `SHA256SUMS.txt` da mesma página.

## O que ele abre

| Formato | Jogos | O que dá para fazer |
| --- | --- | --- |
| `.iwd` | WaW, BO1 | ver, ouvir, extrair, testar, inserir, apagar |
| `.ff` | WaW, BO1, BO2 (PC) | ver e extrair todos os itens: imagens, scripts, modelos, materiais, sons, efeitos, menus, mapas e tabelas; apagar qualquer item e inserir os tipos listados abaixo |
| `.ipak` | BO2 | ver, extrair, inserir e apagar texturas |
| `.sabs`, `.sabl` | BO2 | ouvir, extrair, substituir e silenciar sons |
| `.zip`, `.rar`, `.7z`, `.tar`, `.gz`, `.zst` | | abrir e extrair; criar todos, menos `.rar`; inserir e apagar em `.zip`, `.7z` e `.tar` |

- **Imagens:** IWI dos três jogos, DDS, PNG, JPG, TGA, BMP, GIF, WebP, TIFF e ICO. Tem zoom, transparência e canal alfa.
- **Áudio:** PCM, MS-ADPCM, FLAC, WMA, MP3, OGG, M4A e AIFF, com forma de onda, volume e repetição.
- **PNG e WAV:** com essa opção marcada, a extração converte as texturas e os sons do jogo.
- **Descompilar GSC/CSC:** com essa opção marcada, a extração grava os scripts compilados do BO2 como código-fonte. A prévia mostra o script descompilado ou o compilado original. Os scripts de WaW e BO1 já vêm em texto.
- **Tudo em arquivo legível:** efeitos (`fx`), colisão, dados de mapa, bancos de som e os demais tipos sem formato próprio saem em JSON, com os nomes dos campos do jogo. Os menus de BO1 e BO2 saem em `.menu`.
- **Progresso:** extrair, criar e testar mostram uma barra de 0 a 100%.
- **Arrastar para fora:** segure um ou mais itens e solte numa pasta aberta ou na área de trabalho para extrair ali.
- **Modo de edição:** uma chave na barra de cima e em Opções. Desligada, que é o padrão, o programa só abre, mostra, extrai e testa: inserir, criar, editar, apagar, copiar, colar, recortar, desfazer e refazer não funcionam.
- **Extrair:** um botão só, com menu: extrair tudo ou a seleção para onde você escolher, extrair aqui (na pasta do pacote) e extrair em pasta (numa pasta com o nome do pacote).
- **Botão +:** fica em cima da lista, antes do endereço. Com o modo de edição ligado, tem duas opções. Inserir põe arquivos do disco na pasta aberta do pacote, o que também dá para fazer pelo botão direito ou soltando os arquivos na janela. Criar faz um arquivo de texto novo e vazio.
- **Botão direito:** num item, vale para ele ou para a seleção. Num ponto vazio da lista, ou numa pasta vazia, vale para a pasta aberta: inserir, criar, colar, desfazer, selecionar tudo e extrair.
- **Retângulo de seleção:** segure `Alt` e o botão esquerdo e arraste por cima da lista. Os itens que o retângulo toca são escolhidos, como no Windows. A partir de um ponto vazio, nem precisa do `Alt`. Com `Shift`, ele soma ao que já estava escolhido, e com `Ctrl` inverte a escolha dos itens que toca. Perto da borda, a lista rola sozinha, e `Esc` desiste. Sem o `Alt`, arrastar um item continua sendo extrair para fora.
- **Copiar texto:** leva o texto da prévia inteiro para a área de transferência.
- **Editor de scripts:** com o modo de edição ligado, dois cliques num script ou em outro arquivo de texto abrem o editor na parte de baixo da janela, cada arquivo na sua aba. Veja "Criar e editar scripts".
- **Editar:** com o modo de edição ligado, apagar, copiar, colar, recortar, desfazer e refazer, pelo teclado, pelo menu Editar ou pelo botão direito. Veja "Apagar, copiar, colar e desfazer".
- **Aplicar alterações:** o que você muda num pacote fica pendente até apertar esse botão, que só aparece quando há algo para gravar. Veja "Aplicar alterações".
- **Endereço clicável:** cada trecho do caminho, no disco e dentro do pacote, leva à pasta correspondente.
- **Opções:** português ou inglês, modo de edição, tema roxo escuro, escuro, azul escuro, laranja escuro ou branco, filtros no pacote inteiro ou só na pasta aberta, autocompletar no editor, quais avisos aparecem, cópia do original e integração com o Explorer.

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
- Efeitos (`fx`), mapas, menus do BO1 e BO2, `techniqueset` e `tracer` só podem ser extraídos.
- Os sons de dentro de um `.ff` do WaW ou do BO1 podem ser trocados: dê ao arquivo o nome do som que ele substitui. Sons novos entram na pasta `sound` de um `.iwd`. No BO2, os sons ficam nos `.sabs` e `.sabl`.
- As imagens dos `.ff` ficam nos `.iwd` (WaW e BO1) ou `.ipak` (BO2). No BO2, insira a imagem no `.ff` e no `.ipak`.
- Um `.ff` do BO2 regravado perde a assinatura digital. O Plutonium aceita; o jogo original recusa. Sem a assinatura, o arquivo só abre com o nome que tinha ao ser gravado.
- `.sabs` e `.sabl` só aceitam trocar sons que já existem, porque a lista de sons fica no `.ff`. Num `.sabl`, um som maior do que o original pode não carregar.

## Criar e editar scripts

- **Criar:** no botão + ou no botão direito, escolha o tipo (GSC, CSC, JSON, CFG, CSV, TXT, MENU, STR, VISION e outros; "Outro tipo" aceita qualquer extensão) e o nome. O arquivo nasce vazio e abre no editor. Pelo botão direito numa pasta, ele nasce dentro dela; também dá para escrever `pasta/nome`. A janela mostra em que lugar do pacote ele vai ficar.
- Numa pasta do disco, Criar faz o arquivo no próprio disco.
- **Abrir:** dois cliques no arquivo, ou "Abrir no editor" no botão direito, só com o Modo de edição ligado. Scripts compilados aparecem descompilados. Para abrir vários de uma vez, até 30, selecione os arquivos e aperte `Enter` ou use o botão direito.
- **Abas:** cada arquivo fica na sua aba, e podem ser de pacotes diferentes ou do disco. Ao ir para outra aba e voltar, o texto, o cursor, a rolagem e o desfazer estão como você deixou. Uma bolinha marca a aba com algo por salvar. Abrir de novo um arquivo que já está aberto só mostra a aba dele.
- `Ctrl+Tab` e `Ctrl+Shift+Tab` trocam de aba. `Ctrl+W`, o ✕ da aba ou o botão do meio do mouse fecham. O botão direito numa aba também salva todas, fecha as outras ou fecha todas. As abas de um mesmo pacote são salvas juntas, de uma vez: se um script tiver um erro, a aba dele aparece com o motivo e nenhuma delas entra pela metade.
- **Salvar:** `Ctrl+S` ou o botão Salvar. O script é compilado de novo, ou continua em texto, com os comentários, se já estava em texto no pacote. A mudança entra na versão pendente do pacote; falta então Aplicar alterações. Um arquivo do disco é gravado na hora.
- Se o script tiver um erro, nada muda: a mensagem aparece em vermelho e o cursor vai para a linha e a coluna do erro.
- Com o cursor fora do editor e nada para salvar nele, `Ctrl+S` aplica as alterações, como antes. Aplicar também salva os textos de pacotes que estão nas abas.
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

Inserir, criar, editar, substituir, apagar, colar e recortar mudam só uma versão pendente do pacote. A lista, a prévia, a extração e o teste já mostram essa versão, e o título da janela ganha um `*`.

- **Aplicar alterações** (`Ctrl+S`) grava no arquivo original. Uma janela confirma antes, com OK, Cancelar e Não lembrar novamente. Na primeira vez, o original é guardado ao lado como `.bak`, o que dá para desligar em Opções.
- **Descartar** volta ao que está gravado.
- Fechar o programa com algo pendente pergunta se é para aplicar.
- Se outro programa mudar o arquivo no meio do caminho, o CODRAR não passa por cima.
- Em Opções, "Avisar antes de" liga e desliga cada janela: inserir, criar ou apagar, substituir itens do pacote, aplicar as alterações e substituir arquivos ao extrair.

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

- Os `.menu` são reconstruídos a partir do pacote: comentários e macros do original não existem mais nele. Funções de menu cujo nome não pôde ser confirmado aparecem como `functionN`.
- Imagem cujos pixels não estão no `.ff` nem nos IWD ou IPAK do jogo sai como JSON, com os dados dela e um aviso.
- Itens marcados como "Referência" são citados pelo pacote e ficam em outro arquivo do jogo.
- Não cria pacotes do jogo do zero.
- Um `.ff` com dois itens de mesmo nome e conteúdos diferentes, que alguns mods têm, abre e extrai, mas não aceita mudanças.
- WMA usa o decodificador do próprio Windows. As edições "N" precisam do Media Feature Pack.

## Atalhos

`Ctrl+O` abrir, `Ctrl+E` extrair, `Ctrl+F` buscar, `Ctrl+A` selecionar tudo, `Ctrl+C` copiar, `Ctrl+X` recortar, `Ctrl+V` colar, `Delete` apagar, `Ctrl+Z` desfazer, `Ctrl+Y` ou `Ctrl+Shift+Z` refazer (os seis pedem o Modo de edição), `Ctrl+S` salvar o que está no editor ou aplicar as alterações, `Ctrl+Espaço` sugestões no editor, `Ctrl+Tab` e `Ctrl+Shift+Tab` trocar de aba no editor, `Ctrl+W` fechar a aba, `Alt` e arrastar selecionar vários itens, `Backspace` subir um nível, `Espaço` tocar ou pausar.

## Linha de comando

```
CODRAR.exe <arquivo> [--item <caminho dentro do pacote>]
CODRAR.exe --extrair-aqui <arquivo>
CODRAR.exe --extrair-pasta <arquivo>
CODRAR.exe --extrair-para <arquivo>
CODRAR.exe --compactar <arquivo ou pasta>
CODRAR.exe --remover-integracao
```

`--direct3d` desenha a janela com Direct3D em vez de OpenGL; o programa já troca sozinho se o OpenGL falhar. `--captura <imagem.png>` salva a janela e fecha o programa; serve para testes. `--remover-integracao` desfaz a integração com o Explorer feita por aquele executável. O `codrar-cli` faz as mesmas operações no terminal; `codrar-cli insert <pacote> <arquivos> [-f <pasta>]` insere, e `codrar-cli delete <pacote> <itens>` apaga. Os dois gravam direto no arquivo, sem aviso.

## Compilar

Precisa do Rust 1.100 e das ferramentas de C++ do Visual Studio.

```
cargo build --release
cargo test --release
```

| Pasta | Conteúdo |
| --- | --- |
| `desktop` | janela (egui) |
| `crates/codrar-formats` | leitura e gravação de IWI, IPAK, SAB e áudio, e leitura de FF |
| `crates/rustyrar-core` | operações de abrir, extrair, criar, inserir, apagar e testar |
| `crates/rustyrar-cli` | linha de comando |
| `installer` | instalador e desinstalador |
| `tools` | geradores de dados e `pacotes.ps1`, que gera o .zip e o instalador |

## Licença

Copyright (C) 2026 AndreTOQU3. GPL-3.0, veja [LICENSE](LICENSE). Os avisos de tudo o que o programa inclui estão em [THIRD-PARTY.txt](THIRD-PARTY.txt).

- Baseado no [Rustyrar 0.3.1](https://github.com/Sujalx77/Rustyrar), de Sujalx7 (MIT).
- Inclui o Unlinker e o Linker do [OpenAssetTools](https://github.com/Laupetin/OpenAssetTools) 0.34.1 (GPL-3.0), usados para converter parte dos itens dos `.ff` e para regravar esses arquivos. As descrições das estruturas dos jogos em `crates/codrar-formats/assets/schema` foram geradas a partir do código dele por `tools/schema.py`.
- Inclui o [GSC Tool](https://github.com/xensik/gsc-tool) 1.6.2, de xensik (GPL-3.0), usado para compilar e descompilar os scripts do BO2.
- Os `.rar` são lidos pela biblioteca [rars](https://github.com/bitplane/rars) (Apache-2.0).
- As sugestões do editor, em `desktop/assets/words.txt`, são só nomes de funções, parâmetros e campos, tirados dos scripts dos jogos por `tools/words.py`.

Projeto de fãs, sem ligação com a Activision, a Treyarch ou a Infinity Ward. Nenhum arquivo dos jogos é distribuído.
