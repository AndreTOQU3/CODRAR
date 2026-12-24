# CODRAR manual

[Português](MANUAL.pt-BR.md)

Each part teaches one task, step by step.

- [Before you start](#before-you-start)
- [Open and search](#open-and-search)
- [Extract files](#extract-files)
- [What can be converted](#what-can-be-converted)
- [Images and textures](#images-and-textures)
- [Sounds and music](#sounds-and-music)
- [Models](#models)
- [Move an item from one CoD to another](#move-an-item-from-one-cod-to-another)
- [Animations](#animations)
- [Weapons](#weapons)
- [Scripts](#scripts)
- [Make a mod from scratch](#make-a-mod-from-scratch)
- [Good habits](#good-habits)
- [Common problems](#common-problems)
- [Shortcuts](#shortcuts)

## Before you start

Every change follows the same order: turn on editing, change, check and apply.

1. Make a copy of the mod's folder. Never edit the game's original files.
2. Open the mod's package, such as `mod.ff`.
3. Turn on **Edit mode**, in the top bar. Without it, the program only shows and extracts.
4. Make the change. It stays pending: the list and the preview already show the result, but the original file has not changed yet.
5. Press **Apply changes**, or `Ctrl+S`, to save.

The first time you save, the original is kept next to the file, as `mod.ff.bak`. `Ctrl+Z` undoes up to 20 changes while the program is open, even after applying. To go back to the original later, delete `mod.ff` and take the `.bak` off the name of the copy.

**Game folder.** The textures and materials of many items are in the game's packages. CODRAR finds the folder through Plutonium. If it does not, the **Choose the game folder…** button appears: pick the folder that has the `zone` folder inside.

**What each file is**

| File | What it holds | Games |
| --- | --- | --- |
| `.ff` | scripts, models, weapons, materials, animations and the sound list | WaW, BO1, BO2 |
| `.iwd` | images and sounds, and also scripts in many mods | WaW, BO1 and BO2 mods |
| `.ipak` | images | BO2 |
| `.sabs` | music and long sounds | BO2 |
| `.sabl` | short sounds | BO2 |

## Open and search

![The CODRAR window with a mod open](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/janela-en.png)

- **Open a package:** the **Open** button, `Ctrl+O`, or drag the file onto the window.
- **Open the mod's whole folder:** **Load folder**, or `Ctrl+Shift+O`. The folder appears as a tree, and the textures in one file complete the preview of the others.
- **Find an item in the open package:** `Ctrl+F` and part of the name.
- **Find an item in the whole game:** **Tools > Search the whole game**, or `Ctrl+Shift+G`. The first read can take up to about 40 seconds, and the next ones are immediate.
- **Find a word inside the scripts:** **Tools > Search in texts**, or `Ctrl+Shift+F`. Clicking a result opens the editor at that line.

An item marked as a reference is only mentioned by the package: its content is in another game file. Search the whole game to find where it is.

## Extract files

1. Open the package and select the items. `Ctrl+A` selects all of them.
2. In the top bar, check what you want:
   - **PNG and WAV**: textures come out as PNG and sounds as WAV.
   - **Decompile GSC/CSC**: BO2 scripts come out as text.
3. Open the **Extract** menu and choose:
   - **Extract all…** or **Extract selection…**, to the folder you pick.
   - **Extract here**, in the package's folder.
   - **Extract to folder**, in a folder with the package's name.

You can also drag items from the list to a Windows folder. Extracting does not need edit mode.

To extract from the terminal:

```
codrar-cli extract mod.ff -o folder --convert --decompile
```

## What can be converted

Conversion is automatic: insert the common file and the program writes it in the game's format.

| Type | You insert | Becomes in the game | Comes out as |
| --- | --- | --- | --- |
| Image | PNG, JPG, TGA, BMP, GIF, WebP, TIFF, DDS | IWI | IWI or PNG |
| Sound | WAV, MP3, OGG, FLAC, M4A, AIFF | MS-ADPCM (WaW, BO1), FLAC or PCM (BO2) | the original or WAV |
| Model | GLB | `xmodel`, with materials and textures | JSON with GLB |
| Animation | GLB with the game's bones | `xanim` | `xanim`, or GLB from the preview |
| BO2 script | GSC or CSC as text | compiled | compiled or text |
| WaW and BO1 script | GSC or CSC as text | text | text |
| Table | CSV | `stringtable` | CSV |
| Weapon | the weapon file, in fields | `weapon` | the weapon file |

These come out but cannot go back in: maps, BO1 and BO2 menus, `techniqueset` and `tracer`. Effects (`fx`) come out as JSON and cannot be rebuilt from it, but they can be copied whole between two `.ff` files of the same game.

## Images and textures

### Replace a texture

1. Open the file that holds the image: the mod's `.iwd`, in the `images` folder, or the `.ipak`, in BO2.
2. Extract the image with **PNG and WAV** checked and edit the PNG. Keep the original size.
3. Back in CODRAR, click the image in the list and drop the PNG on the window. With the same name, it takes the place of the old one. With another name, choose **Replace**.
4. Apply the changes.
5. Make the same replacement in the `.ff` that uses the image:
   - in BO2, when the pixels are in an `.ipak`, because the `.ff` stores a code for each version of the image;
   - in WaW and BO1, when the size of the image changed.

### Add a new image

Open the package's image folder and drop the file there. The file name becomes the image's name in the game. Prefer sides of 256, 512, 1024 or 2048 pixels.

A new image only appears if a material uses its name. When you add a model from a `.glb`, CODRAR creates the material and sets the texture for you.

### Fix missing textures (BO2)

Open `mod.ff`, go to **Tools > Check the mod** and use **Fix the textures**.

## Sounds and music

### Add new music or a new sound

![The window for a new sound](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/som-en.png)

1. Open `mod.ff` and turn on edit mode.
2. Drop the audio on the window, or use **Tools > Add new sounds**. You can add several at once.
3. Fill in the window:

| Field | For music | For an effect, such as a door |
| --- | --- | --- |
| **Name in the game** | a short name, such as `mus_town` | `door_open` |
| **Where it plays** | 2D | 3D |
| **Stays**, BO2 only | Disk | Memory |
| **Volume** | starts at 50%. At 100%, it plays as in the file | 50% to 100% |
| **Loops** | if it should start again by itself | usually no |

4. Press **Add** and apply the changes.
5. Play the sound from a script. The window shows the line ready to copy:

```
player playlocalsound( "mus_town" );
```

The audio goes in a file next to the `.ff`, with `_codrar` in its name. Take that file along when you copy the mod.

### Replace music that already plays in the game

**If the sound is in one of your mod's files:**

1. Open the `.sabs` or `.sabl` (BO2), the `.iwd` or the `.ff` (WaW and BO1).
2. Click the old sound and drop the new audio on the window.
3. Choose **Replace** and apply. If the file has the same name as the sound, it goes straight in.

In a `.sabl`, use a sound of the same length or shorter.

**If the sound belongs to the game itself:** add the music as a new sound in your `mod.ff` and change the name in the script.

1. Use **Search in texts** to find the old sound's name in the script.
2. Open the result, change the old name to the new one and save with `Ctrl+S`.
3. Apply the changes.

### Change the volume

- **Of one audio file:** open the preview, change **Volume in the game**, listen and press **Save volume**. It goes up to 400%.
- **In a `.ff` sound list:** **Tools > Package sounds** shows the volume, the distance and the loop. You can change several at once.

## Models

### Add a new model

![The window for a new model](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/modelo-en.png)

1. Have the model as `.glb`, with the textures inside. In Blender, export as glTF Binary.
2. Open `mod.ff`, turn on edit mode and drop the `.glb` on the window.
3. Check the preview, the name and the height. The window says how many metres the model will have in the game.
4. Keep **Automatic collision** checked if the player should not walk through the model. Zombies still can.
5. Press **Add** and apply the changes.
6. Copy the lines the window shows into your script:

```
precachemodel( "my_model" );
obj = spawn( "script_model", origin );
obj setmodel( "my_model" );
```

If the model has too many triangles, CODRAR reduces them by itself as far as it keeps the same look.

### Replace a model

1. Open the `.ff` and click the old model, in the `xmodel` folder.
2. In the preview, press **Replace…**.
3. Choose a `.glb`, or a `.ff` with the model you want. For a `.ff`, a list of its models appears.
4. Check it and press **Replace**.

The new model appears everywhere that already used the old one, without changing any script.

### Replace a weapon or a character (experimental)

Follow the steps above and keep **Use the bones of the game model** checked. This way, the game's animations keep moving the new model.

- **Character:** the head is usually a separate model. Replace it too, or check **Only the body parts that the game model has**.
- **Weapon:** there is one model for the hand and another for the ground. Their names are in the weapon's `gunModel` and `worldModel` fields. Replace both.
- **Weapon from another game:** keep **Only the pieces that the game model has** checked, to leave out the silencer and the large magazine.
- **Wrong position:** use **Turn**, the size and **Automatic position**.

Then open an animation in the package and choose the new model to see how it moves.

### Bring in a model from the same game

1. Open your `mod.ff`.
2. Use **Search the whole game** and pick the model.
3. Press **Bring into** your mod. Everything it uses comes along: materials, images and techniques.

## Move an item from one CoD to another

Models, animations, images, sounds and tables move between WaW, BO1 and BO2, in any direction.

| Item | Moves? | How |
| --- | --- | --- |
| Model | Yes | copy and paste, one at a time. Colors, relief and shine are converted |
| Animation | Yes | copy and paste. It only moves a model with bones of the same name |
| Image | Yes | copy and paste, or extract as PNG and insert. In BO2, put it in the `.ipak` and in the `.ff` |
| Sound | Yes | extract as WAV and use **Add new sounds** |
| CSV table | Yes | copy and paste |
| Script | Partly | extract as text, insert it and use **Check the scripts**, because each game has its own functions |
| Weapon | Not directly | replace the model of a weapon of the target game and adjust its fields |
| A material alone | No | it comes along with the model |
| Effect, menu, map | No | only between two `.ff` files of the same game, for effects |

### Step by step with a model

1. Open the source game's `.ff` and click the model, in the `xmodel` folder.
2. Copy it with `Ctrl+C`.
3. Open the target game's `mod.ff`, with edit mode on.
4. Paste it with `Ctrl+V`. The window shows the model and says what will be converted.
5. Choose the name, press **Add** and apply the changes.

To put the model in the place of an existing one, use **Replace…** and choose the other game's `.ff`.

### Example: the BO1 M1911 in BO2

![The window that replaces a weapon model](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/trocar-en.png)

1. In the BO2 `mod.ff`, click `t6_wpn_pistol_m1911_view`. If it is not in the mod, bring it in by searching the whole game.
2. Press **Replace…** and choose BO1's `common_zombie.ff`.
3. In the list, choose `t5_weapon_1911_viewmodel`.
4. Keep **Use the bones of the game model** and **Only the pieces that the game model has** checked.
5. Press **Replace** and apply the changes.

## Animations

![The preview of a weapon animation](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/animacao-en.png)

Click an item in the `xanim` folder to see the animation playing. If the chosen model is not the right one, change **Hands**, **Held** or **Model**.

### Change an animation in Blender

1. In the preview, press **Save as .glb**.
2. Open the file in Blender and change the movement. Do not rename the bones.
3. Export it as `.glb` again.
4. In CODRAR, press **Change…** and choose the file.
5. Press **Replace** and apply the changes.

The same window changes the speed, in **Frames per second**, and creates an animation with another name. A new animation only plays if a weapon or a script asks for its name.

## Weapons

### Change the damage, the ammo and the rest

![A weapon open in fields](https://raw.githubusercontent.com/AndreTOQU3/CODRAR/main/docs/manual/arma-en.png)

1. Open `mod.ff` and turn on edit mode.
2. If the weapon is not there yet, use **Search the whole game** and **Bring into** your mod. The models, animations and effects come along.
3. In the `weapon` folder, double-click the weapon. It opens in fields.
4. Change the values. The filter box finds any field by name.
5. Save with `Ctrl+S` and apply the changes.

The most used fields are in **Main**:

| To change | Field | Name in the file |
| --- | --- | --- |
| Damage up close and far away | Damage up close, Damage far away | `damage`, `minDamage` |
| Damage range | Full damage up to | `maxDamageRange` |
| Headshots | Head multiplier | `locHead` |
| Bullets in the magazine | Clip size | `clipSize` |
| Total ammo | Max ammo, Starting ammo | `maxAmmo`, `startAmmo` |
| Rate of fire | Between shots, in seconds | `fireTime` |
| Automatic or not | Fire type | `fireType` |
| Reload time | Reload, in seconds | `reloadTime` |
| Walking speed | Walking speed | `moveSpeedScale` |
| Aiming zoom | Field of view when aiming | `adsZoomFov`, or `adsZoomFov1` in BO2 |
| Looks | Viewmodel, World model | `gunModel`, `worldModel` |

A lower `fireTime` makes the weapon faster: `0.1` is 10 shots per second. A lower field of view zooms in more.

Uncheck **Fields** to see the weapon as text.

## Scripts

### Decompile

- **Just to read:** click a BO2 `.gsc` or `.csc`. The preview already shows the text.
- **To save as files:** check **Decompile GSC/CSC** and extract.

WaW and BO1 scripts are already text. BO2 scripts do not keep the comments.

### Edit and compile

1. With edit mode on, double-click the script.
2. Edit it. `Tab` accepts the suggestion in the list, and `F12` opens the script where a function is.
3. Save with `Ctrl+S`. CODRAR compiles by itself. If there is an error, nothing changes, and the cursor goes to the line with the error.
4. Apply the changes.

To compile a file that is already on your computer, drop the `.gsc` on the BO2 `.ff`, in the folder where it should be. To get the compiled file, extract with **Decompile GSC/CSC** unchecked.

### Check all the scripts

**Tools > Check the scripts** shows writing errors, functions that do not exist and calls with too many or too few values.

### The 64 KB limit of BO2

The names and texts of a compiled script can add up to 64 KB. In **Options > BO2 script limit**:

- **Vanilla:** CODRAR refuses a script over the limit and says how many bytes to cut.
- **Modern:** CODRAR has no limit. The game may still refuse the script.

To make a script smaller, shorten the names of variables or move functions to another file.

## Make a mod from scratch

### With a project

1. Create a folder and put each file at the path it has in the game, such as `scripts/zm/mine.gsc` or `images/photo.png`.
2. Put the audio files in the `new_sounds` folder.
3. Go to **Tools > Mod project** and choose the folder, the game and the name of the packages.
4. Press **Build**. The finished packages go to the target folder.

When you change a file, just build again. **Add to a mod** joins the project to a finished mod, without changing its folder.

### With an empty package

Use **Tools > New package**, or `Ctrl+N`, and choose the game and the name. Then drop the files on it.

## Good habits

1. **Work on a copy of the mod.** The `.bak` only keeps the first version.
2. **Change one thing at a time** and open the game. If something breaks, you know what it was.
3. **Use the whole folder:** **Load folder** is better than opening file by file.
4. **Check before opening the game:** **Check the mod** shows what is missing, and **Check the scripts** shows the errors.
5. **Close the game before applying.** With the mod loaded, the game holds the files.
6. **Copy the whole mod**, with the files that have `_codrar` in their names.
7. **Compare when something breaks:** **Compare with another package** shows everything that changed from the `.bak` or from your copy.
8. **Prefer replacing to creating.** A replaced item already appears in the game, and a new item needs a script that calls it.
9. **Use short names**, in lowercase and without accents, for sounds, models and images.
10. **Read the license** of a model or a song before publishing the mod.

## Common problems

| What happens | Why | What to do |
| --- | --- | --- |
| The edit buttons are grayed out | edit mode is off | turn on **Edit mode** |
| The model appears gray | the texture is in another package | choose the game folder in the preview's notice, or use **Load folder** |
| "This .ff only mentions the model" | the content is in another package | find the item with **Search the whole game** |
| A BO2 `.ff` does not open after being renamed | the name is part of the file | go back to the old name and use **Tools > Rename package** |
| The new sound does not play | the file with `_codrar` in its name is missing, or the name in the script is different | copy the file along and check the name |
| The texture does not change in BO2 | the `.ff` still asks for the old version | insert the same image in the `.ff` and in the `.ipak` |
| Changes cannot be applied | the game is using the file | close the game and apply again |
| "The script is over the game limit" | more than 64 KB of names and texts | shorten names, or split the script |

## Shortcuts

| Key | What it does |
| --- | --- |
| `Ctrl+O` | opens a file |
| `Ctrl+Shift+O` | loads a folder |
| `Ctrl+E` | extracts |
| `Ctrl+S` | saves the editor's text, or applies the changes |
| `Ctrl+Z`, `Ctrl+Y` | undoes and redoes |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | copies, cuts and pastes items |
| `F2` | renames an item |
| `Ctrl+F` | searches the list or the text |
| `Ctrl+H` | finds and replaces in the text |
| `Ctrl+Shift+F` | searches the package's texts |
| `Ctrl+Shift+G` | searches the whole game |
| `F12` | goes to the function |
| `Ctrl+N` | creates a package |
| `Space` | plays or pauses the audio |
