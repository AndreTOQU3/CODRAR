# Manual do CODRAR

[English](MANUAL.md)

Cada parte ensina uma tarefa, passo a passo. O nome de cada botão aparece em português e, entre parênteses, em inglês, porque o programa tem os dois idiomas.

- [Antes de começar](#antes-de-começar)
- [Abrir e procurar](#abrir-e-procurar)
- [Extrair arquivos](#extrair-arquivos)
- [O que dá para converter](#o-que-dá-para-converter)
- [Imagens e texturas](#imagens-e-texturas)
- [Sons e músicas](#sons-e-músicas)
- [Modelos](#modelos)
- [Levar um item de um CoD para outro](#levar-um-item-de-um-cod-para-outro)
- [Animações](#animações)
- [Armas](#armas)
- [Scripts](#scripts)
- [Criar um mod do zero](#criar-um-mod-do-zero)
- [Melhores formas de usar o programa](#melhores-formas-de-usar-o-programa)
- [Problemas comuns](#problemas-comuns)
- [Atalhos](#atalhos)

## Antes de começar

Toda mudança segue a mesma ordem: ligar a edição, mudar, conferir e aplicar.

1. Faça uma cópia da pasta do mod. Nunca edite os arquivos originais do jogo.
2. Abra o pacote do mod, como o `mod.ff`.
3. Marque **Modo de edição** (*Edit mode*), na barra de cima. Sem isso, o programa só mostra e extrai.
4. Faça a mudança. Ela fica pendente: a lista e a prévia já mostram o resultado, mas o arquivo original ainda não mudou.
5. Aperte **Aplicar alterações** (*Apply changes*), ou `Ctrl+S`, para gravar.

Na primeira gravação, o original fica guardado ao lado, como `mod.ff.bak`. `Ctrl+Z` desfaz até 20 mudanças enquanto o programa estiver aberto, mesmo depois de aplicar. Para voltar ao original mais tarde, apague o `mod.ff` e tire o `.bak` do nome da cópia.

**Pasta do jogo.** As texturas e os materiais de muitos itens ficam nos pacotes do jogo. O CODRAR acha a pasta pelo Plutonium. Se não achar, aparece o botão **Escolher a pasta do jogo…** (*Choose the game folder…*): escolha a pasta que tem a pasta `zone` dentro.

**O que é cada arquivo**

| Arquivo | O que guarda | Jogos |
| --- | --- | --- |
| `.ff` | scripts, modelos, armas, materiais, animações e a lista de sons | WaW, BO1, BO2 |
| `.iwd` | imagens e sons, e também scripts em muitos mods | WaW, BO1 e mods do BO2 |
| `.ipak` | imagens | BO2 |
| `.sabs` | músicas e sons longos | BO2 |
| `.sabl` | sons curtos | BO2 |

## Abrir e procurar

![A janela do CODRAR com um mod aberto](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/janela-pt.png)

- **Abrir um pacote:** botão **Abrir** (*Open*), `Ctrl+O`, ou arraste o arquivo para a janela.
- **Abrir a pasta inteira do mod:** **Carregar pasta** (*Load folder*), ou `Ctrl+Shift+O`. A pasta aparece em árvore, e as texturas de um arquivo completam a prévia dos outros.
- **Achar um item no pacote aberto:** `Ctrl+F` e parte do nome.
- **Achar um item no jogo inteiro:** **Ferramentas > Procurar no jogo inteiro** (*Tools > Search the whole game*), ou `Ctrl+Shift+G`. A primeira leitura pode levar até uns 40 segundos, e as próximas são imediatas.
- **Achar uma palavra dentro dos scripts:** **Ferramentas > Buscar nos textos** (*Tools > Search in texts*), ou `Ctrl+Shift+F`. Um clique no resultado abre o editor naquela linha.

Um item marcado como referência só é citado pelo pacote: o conteúdo está em outro arquivo do jogo. Use a busca no jogo inteiro para achar onde ele está.

## Extrair arquivos

1. Abra o pacote e escolha os itens. `Ctrl+A` escolhe todos.
2. Na barra de cima, marque o que quiser:
   - **PNG e WAV** (*PNG and WAV*): as texturas saem em PNG e os sons em WAV.
   - **Descompilar GSC/CSC** (*Decompile GSC/CSC*): os scripts do BO2 saem como texto.
3. Abra o menu **Extrair** (*Extract*) e escolha:
   - **Extrair tudo…** (*Extract all…*) ou **Extrair seleção…** (*Extract selection…*), para a pasta que você indicar.
   - **Extrair aqui** (*Extract here*), na pasta do pacote.
   - **Extrair em pasta** (*Extract to folder*), numa pasta com o nome do pacote.

Também dá para arrastar os itens da lista para uma pasta do Windows. Extrair não precisa do modo de edição.

Para extrair pelo terminal:

```
codrar-cli extract mod.ff -o pasta --convert --decompile
```

## O que dá para converter

A conversão é automática: insira o arquivo comum e o programa grava no formato do jogo.

| Tipo | Você coloca | Vira no jogo | Sai na extração |
| --- | --- | --- | --- |
| Imagem | PNG, JPG, TGA, BMP, GIF, WebP, TIFF, DDS | IWI | IWI ou PNG |
| Som | WAV, MP3, OGG, FLAC, M4A, AIFF | MS-ADPCM (WaW, BO1), FLAC ou PCM (BO2) | o original ou WAV |
| Modelo | GLB | `xmodel`, com materiais e texturas | JSON com GLB |
| Animação | GLB com os ossos do jogo | `xanim` | `xanim`, ou GLB pela prévia |
| Script do BO2 | GSC ou CSC em texto | compilado | compilado ou texto |
| Script do WaW e do BO1 | GSC ou CSC em texto | texto | texto |
| Tabela | CSV | `stringtable` | CSV |
| Arma | arquivo da arma, em campos | `weapon` | arquivo da arma |

Só saem, e não voltam: mapas, menus do BO1 e do BO2, `techniqueset` e `tracer`. Os efeitos (`fx`) saem em JSON e não podem ser montados de novo, mas podem ser copiados inteiros entre dois `.ff` do mesmo jogo.

## Imagens e texturas

### Trocar uma textura

1. Abra o arquivo que guarda a imagem: o `.iwd` do mod, na pasta `images`, ou o `.ipak`, no BO2.
2. Extraia a imagem com **PNG e WAV** (*PNG and WAV*) marcado e edite o PNG. Mantenha o tamanho original.
3. Volte ao CODRAR, clique na imagem na lista e solte o PNG na janela. Com o mesmo nome, ele entra no lugar da antiga. Com outro nome, escolha **Trocar** (*Replace*).
4. Aplique as alterações.
5. Faça a mesma troca no `.ff` que usa a imagem:
   - no BO2, quando os pixels estão num `.ipak`, porque o `.ff` guarda um código de cada versão da imagem;
   - no WaW e no BO1, quando o tamanho da imagem mudou.

### Colocar uma imagem nova

Abra a pasta de imagens do pacote e solte o arquivo nela. O nome do arquivo vira o nome da imagem no jogo. Prefira lados de 256, 512, 1024 ou 2048 pixels.

Uma imagem nova só aparece se algum material usar o nome dela. Ao adicionar um modelo por `.glb`, o CODRAR já cria o material e põe a textura.

### Corrigir texturas que faltam (BO2)

Abra o `mod.ff`, vá em **Ferramentas > Conferir o mod** (*Tools > Check the mod*) e use **Corrigir as texturas** (*Fix the textures*).

## Sons e músicas

### Adicionar uma música ou um som novo

![A janela de um som novo](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/som-pt.png)

1. Abra o `mod.ff` e ligue o modo de edição.
2. Solte o áudio na janela, ou use **Ferramentas > Adicionar sons novos** (*Tools > Add new sounds*). Dá para pôr vários de uma vez.
3. Preencha a janela:

| Campo | Para uma música | Para um efeito, como uma porta |
| --- | --- | --- |
| **Nome no jogo** (*Name in the game*) | um nome curto, como `mus_town` | `porta_abre` |
| **Onde toca** (*Where it plays*) | 2D | 3D |
| **Fica** (*Stays*), só no BO2 | Disco (*Disk*) | Memória (*Memory*) |
| **Volume** | começa em 50%. Em 100%, toca como no arquivo | de 50% a 100% |
| **Repete** (*Loops*) | se ela deve recomeçar sozinha | normalmente não |

4. Aperte **Adicionar** (*Add*) e aplique as alterações.
5. Chame o som num script. A própria janela mostra a linha pronta:

```
player playlocalsound( "mus_town" );
```

O áudio fica num arquivo ao lado do `.ff`, com `_codrar` no nome. Leve esse arquivo junto quando copiar o mod.

### Trocar uma música que já toca no jogo

**Se o som está num arquivo do seu mod:**

1. Abra o `.sabs` ou `.sabl` (BO2), o `.iwd` ou o `.ff` (WaW e BO1).
2. Clique no som antigo e solte o áudio novo na janela.
3. Escolha **Trocar** (*Replace*) e aplique. Se o arquivo tiver o mesmo nome do som, ele entra direto.

Num `.sabl`, use um som do mesmo tamanho ou menor.

**Se o som é do próprio jogo:** adicione a música como um som novo no seu `mod.ff` e troque o nome no script.

1. Use **Buscar nos textos** (*Search in texts*) para achar o nome do som antigo no script.
2. Abra o resultado, troque o nome antigo pelo novo e salve com `Ctrl+S`.
3. Aplique as alterações.

### Mudar o volume

- **Num áudio:** abra a prévia, mude **Volume no jogo** (*Volume in the game*), ouça e aperte **Guardar volume** (*Save volume*). Vai até 400%.
- **Na lista de sons de um `.ff`:** **Ferramentas > Sons do pacote** (*Tools > Package sounds*) mostra o volume, a distância e a repetição. Dá para mudar vários de uma vez.

## Modelos

### Adicionar um modelo novo

![A janela de um modelo novo](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/modelo-pt.png)

1. Tenha o modelo em `.glb`, com as texturas dentro. No Blender, exporte em glTF Binary.
2. Abra o `mod.ff`, ligue o modo de edição e solte o `.glb` na janela.
3. Confira a prévia, o nome e a altura. A janela diz quantos metros o modelo terá no jogo.
4. Deixe **Colisão automática** (*Automatic collision*) marcada se o jogador não deve atravessar o modelo. Os zumbis ainda passam.
5. Aperte **Adicionar** (*Add*) e aplique as alterações.
6. Copie para o seu script as linhas que a janela mostra:

```
precachemodel( "meu_modelo" );
obj = spawn( "script_model", origin );
obj setmodel( "meu_modelo" );
```

Se o modelo tiver triângulos demais, o CODRAR diminui sozinho até onde ele continua com a mesma aparência.

### Substituir um modelo

1. Abra o `.ff` e clique no modelo antigo, na pasta `xmodel`.
2. Na prévia, aperte **Trocar…** (*Replace…*).
3. Escolha um `.glb`, ou um `.ff` com o modelo que você quer. No caso do `.ff`, aparece a lista dos modelos dele.
4. Confira e aperte **Substituir** (*Replace*).

O modelo novo aparece em todo lugar que já usava o antigo, sem mudar nenhum script.

### Substituir uma arma ou um personagem (experimental)

Siga os passos de cima e deixe marcada a opção **Usar os ossos do modelo do jogo** (*Use the bones of the game model*). Assim, as animações do jogo continuam a mexer o modelo novo.

- **Personagem:** a cabeça costuma ser outro modelo. Troque ela também, ou marque **Só as partes do corpo que o modelo do jogo tem** (*Only the body parts that the game model has*).
- **Arma:** há um modelo para a mão e outro para o chão. Os nomes estão nos campos `gunModel` e `worldModel` da arma. Troque os dois.
- **Arma de outro jogo:** deixe marcada a opção **Só as peças que o modelo do jogo tem** (*Only the pieces that the game model has*), para ficarem de fora o silenciador e o pente grande.
- **Posição errada:** use **Virar** (*Turn*), o tamanho e **Posição automática** (*Automatic position*).

Depois, abra uma animação do pacote e escolha o modelo novo para ver como ele se mexe.

### Trazer um modelo do mesmo jogo

1. Abra o seu `mod.ff`.
2. Use **Procurar no jogo inteiro** (*Search the whole game*) e escolha o modelo.
3. Aperte **Trazer para** o seu mod (*Bring into*). Vem tudo o que ele usa: materiais, imagens e técnicas.

## Levar um item de um CoD para outro

Os modelos, as animações, as imagens, os sons e as tabelas passam entre WaW, BO1 e BO2, em qualquer direção.

| Item | Passa? | Como fazer |
| --- | --- | --- |
| Modelo | Sim | copie e cole, um por vez. As cores, o relevo e o brilho são convertidos |
| Animação | Sim | copie e cole. Ela só mexe um modelo com ossos de mesmo nome |
| Imagem | Sim | copie e cole, ou extraia em PNG e insira. No BO2, ponha no `.ipak` e no `.ff` |
| Som | Sim | extraia em WAV e use **Adicionar sons novos** (*Add new sounds*) |
| Tabela CSV | Sim | copie e cole |
| Script | Em parte | extraia como texto, insira e use **Verificar os scripts** (*Check the scripts*), porque cada jogo tem as suas funções |
| Arma | Não direto | troque o modelo de uma arma do jogo de destino e ajuste os campos dela |
| Material sozinho | Não | ele vem junto com o modelo |
| Efeito, menu, mapa | Não | só entre dois `.ff` do mesmo jogo, no caso dos efeitos |

### Passo a passo com um modelo

1. Abra o `.ff` do jogo de origem e clique no modelo, na pasta `xmodel`.
2. Copie com `Ctrl+C`.
3. Abra o `mod.ff` do jogo de destino, com o modo de edição ligado.
4. Cole com `Ctrl+V`. A janela mostra o modelo e avisa o que será convertido.
5. Escolha o nome, aperte **Adicionar** (*Add*) e aplique as alterações.

Para pôr o modelo no lugar de um que já existe, use **Trocar…** (*Replace…*) e escolha o `.ff` do outro jogo.

### Exemplo: a M1911 do BO1 no BO2

![A janela que troca o modelo de uma arma](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/trocar-pt.png)

1. No `mod.ff` do BO2, clique em `t6_wpn_pistol_m1911_view`. Se ele não estiver no mod, traga pela busca no jogo inteiro.
2. Aperte **Trocar…** (*Replace…*) e escolha `common_zombie.ff`, do BO1.
3. Na lista, escolha `t5_weapon_1911_viewmodel`.
4. Deixe marcadas as opções **Usar os ossos do modelo do jogo** (*Use the bones of the game model*) e **Só as peças que o modelo do jogo tem** (*Only the pieces that the game model has*).
5. Aperte **Substituir** (*Replace*) e aplique as alterações.

## Animações

![A prévia de uma animação de arma](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/animacao-pt.png)

Clique num item da pasta `xanim` para ver a animação tocando. Se o modelo escolhido não for o certo, mude **Mãos** (*Hands*), **Na mão** (*Held*) ou **Modelo** (*Model*).

### Mudar uma animação no Blender

1. Na prévia, aperte **Salvar em .glb** (*Save as .glb*).
2. Abra o arquivo no Blender e mude o movimento. Não mude o nome dos ossos.
3. Exporte de novo em `.glb`.
4. No CODRAR, aperte **Mudar…** (*Change…*) e escolha o arquivo.
5. Aperte **Substituir** (*Replace*) e aplique as alterações.

Na mesma janela dá para mudar a velocidade, em **Quadros por segundo** (*Frames per second*), e criar uma animação com outro nome. Uma animação nova só toca se uma arma ou um script pedir o nome dela.

## Armas

### Mudar o dano, a munição e o resto

![Uma arma aberta em campos](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/arma-pt.png)

1. Abra o `mod.ff` e ligue o modo de edição.
2. Se a arma ainda não estiver nele, use **Procurar no jogo inteiro** (*Search the whole game*) e **Trazer para** o seu mod (*Bring into*). Os modelos, as animações e os efeitos vêm junto.
3. Na pasta `weapon`, dê dois cliques na arma. Ela abre em campos.
4. Mude os valores. O campo de filtro acha qualquer um pelo nome.
5. Salve com `Ctrl+S` e aplique as alterações.

Os campos mais usados ficam em **Principais** (*Main*):

| Para mudar | Campo | Nome no arquivo |
| --- | --- | --- |
| Dano de perto e de longe | Dano de perto, Dano de longe (*Damage up close, Damage far away*) | `damage`, `minDamage` |
| Alcance do dano | O dano de perto vale até (*Full damage up to*) | `maxDamageRange` |
| Tiro na cabeça | Multiplicador na cabeça (*Head multiplier*) | `locHead` |
| Balas no pente | Balas no pente (*Clip size*) | `clipSize` |
| Munição total | Munição máxima, Munição inicial (*Max ammo, Starting ammo*) | `maxAmmo`, `startAmmo` |
| Velocidade dos tiros | Entre um tiro e outro, em segundos (*Between shots*) | `fireTime` |
| Automática ou não | Tipo de disparo (*Fire type*) | `fireType` |
| Tempo de recarga | Recarregar, em segundos (*Reload*) | `reloadTime` |
| Velocidade ao andar | Velocidade ao andar (*Walking speed*) | `moveSpeedScale` |
| Zoom da mira | Campo de visão ao mirar (*Field of view when aiming*) | `adsZoomFov`, ou `adsZoomFov1` no BO2 |
| Aparência | Modelo na mão, Modelo no chão (*Viewmodel, World model*) | `gunModel`, `worldModel` |

Um `fireTime` menor deixa a arma mais rápida: `0.1` são 10 tiros por segundo. Um campo de visão menor aproxima mais a mira.

Desmarque **Campos** (*Fields*) para ver a arma como texto.

## Scripts

### Descompilar

- **Só para ler:** clique num `.gsc` ou `.csc` do BO2. A prévia já mostra o texto.
- **Para salvar em arquivos:** marque **Descompilar GSC/CSC** (*Decompile GSC/CSC*) e extraia.

Os scripts do WaW e do BO1 já são texto. Os do BO2 não guardam os comentários.

### Editar e compilar

1. Com o modo de edição ligado, dê dois cliques no script.
2. Edite. `Tab` aceita a sugestão da lista, e `F12` abre o script em que uma função está.
3. Salve com `Ctrl+S`. O CODRAR compila sozinho. Se houver erro, nada muda, e o cursor vai para a linha do erro.
4. Aplique as alterações.

Para compilar um arquivo que já está no seu computador, solte o `.gsc` no `.ff` do BO2, na pasta em que ele deve ficar. Para ter o arquivo compilado, extraia com **Descompilar GSC/CSC** (*Decompile GSC/CSC*) desmarcado.

### Conferir todos os scripts

**Ferramentas > Verificar os scripts** (*Tools > Check the scripts*) mostra erros de escrita, funções que não existem e chamadas com valores a mais ou a menos.

### O limite de 64 KB do BO2

Os nomes e os textos de um script compilado podem somar até 64 KB. Em **Opções > Limite dos scripts do BO2** (*Options > BO2 script limit*):

- **Vanilla:** o CODRAR recusa um script acima do limite e diz quantos bytes cortar.
- **Modern:** o CODRAR não tem limite. O jogo ainda pode recusar o script.

Para diminuir um script, encurte os nomes das variáveis ou passe funções para outro arquivo.

## Criar um mod do zero

### Com um projeto

1. Crie uma pasta e coloque cada arquivo no caminho que ele tem no jogo, como `scripts/zm/meu.gsc` ou `images/foto.png`.
2. Coloque os áudios na pasta `sons_novos`.
3. Vá em **Ferramentas > Projeto de mod** (*Tools > Mod project*) e escolha a pasta, o jogo e o nome dos pacotes.
4. Aperte **Montar** (*Build*). Os pacotes prontos ficam na pasta de destino.

Ao mudar um arquivo, é só montar de novo. **Completar um mod** (*Add to a mod*) junta o projeto a um mod pronto, sem mudar a pasta dele.

### Com um pacote vazio

Use **Ferramentas > Novo pacote** (*Tools > New package*), ou `Ctrl+N`, e escolha o jogo e o nome. Depois, solte os arquivos nele.

## Melhores formas de usar o programa

1. **Trabalhe numa cópia do mod.** O `.bak` guarda só a primeira versão.
2. **Mude uma coisa por vez** e abra o jogo. Se algo parar, você sabe o que foi.
3. **Use a pasta inteira:** **Carregar pasta** (*Load folder*) é melhor do que abrir arquivo por arquivo.
4. **Confira antes de abrir o jogo:** **Conferir o mod** (*Check the mod*) mostra o que falta, e **Verificar os scripts** (*Check the scripts*) mostra os erros.
5. **Feche o jogo antes de aplicar.** Com o mod carregado, o jogo segura os arquivos.
6. **Copie o mod inteiro**, com os arquivos que têm `_codrar` no nome.
7. **Compare quando algo quebrar:** **Comparar com outro pacote** (*Compare with another package*) mostra tudo o que mudou em relação ao `.bak` ou à sua cópia.
8. **Prefira trocar a criar.** Um item trocado já aparece no jogo, e um item novo precisa de um script que o chame.
9. **Use nomes curtos**, em minúsculas e sem acento, para sons, modelos e imagens.
10. **Veja a licença** de um modelo ou de uma música antes de publicar o mod.

## Problemas comuns

| O que acontece | Por quê | O que fazer |
| --- | --- | --- |
| Os botões de editar estão apagados | o modo de edição está desligado | marque **Modo de edição** (*Edit mode*) |
| O modelo aparece cinza | a textura está em outro pacote | escolha a pasta do jogo no aviso da prévia, ou use **Carregar pasta** (*Load folder*) |
| "Este .ff só cita o modelo" | o conteúdo está em outro pacote | ache o item com **Procurar no jogo inteiro** (*Search the whole game*) |
| Um `.ff` do BO2 não abre depois de mudar de nome | o nome faz parte do arquivo | volte ao nome antigo e use **Ferramentas > Renomear pacote** (*Tools > Rename package*) |
| O som novo não toca | falta o arquivo com `_codrar` no nome, ou o nome no script está diferente | copie o arquivo junto e confira o nome |
| A textura não muda no BO2 | o `.ff` ainda pede a versão antiga | insira a mesma imagem no `.ff` e no `.ipak` |
| Não dá para aplicar | o jogo está usando o arquivo | feche o jogo e aplique de novo |
| "O script passa do limite do jogo" | mais de 64 KB de nomes e textos | encurte nomes, ou divida o script |

## Atalhos

| Tecla | O que faz |
| --- | --- |
| `Ctrl+O` | abre um arquivo |
| `Ctrl+Shift+O` | carrega uma pasta |
| `Ctrl+E` | extrai |
| `Ctrl+S` | salva o texto do editor, ou aplica as alterações |
| `Ctrl+Z`, `Ctrl+Y` | desfaz e refaz |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | copia, recorta e cola itens |
| `F2` | muda o nome de um item |
| `Ctrl+F` | busca na lista ou no texto |
| `Ctrl+H` | localiza e substitui no texto |
| `Ctrl+Shift+F` | busca nos textos do pacote |
| `Ctrl+Shift+G` | procura no jogo inteiro |
| `F12` | vai para a função |
| `Ctrl+N` | cria um pacote |
| `Espaço` | toca ou pausa o áudio |
