# Gera, em pacotes\, o .zip do programa e o instalador da versão em Cargo.toml.
# Uso: powershell -ExecutionPolicy Bypass -File tools\pacotes.ps1
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
$version = [regex]::Match([IO.File]::ReadAllText("$PWD\Cargo.toml"), '(?m)^version = "(.+?)"').Groups[1].Value
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PWD\target" }
# Os executáveis guardam o caminho dos arquivos de código: troca as pastas deste computador por nomes neutros.
$homes = @{ cargo = $(if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$HOME\.cargo" }); codrar = "$PWD" }
$flags = ($homes.GetEnumerator() | ForEach-Object { "'--remap-path-prefix=$($_.Value)=$($_.Key)'" }) -join ', '
$config = "target.x86_64-pc-windows-msvc.rustflags=[$flags]"

function Invoke-Cargo {
    & cargo @args
    if ($LASTEXITCODE) { throw "cargo $args" }
}
Invoke-Cargo build --release --locked --config $config -p codrar -p rustyrar-cli
Invoke-Cargo build --release --locked --config $config -p codrar-instalador --bin Desinstalar

$out = "$PWD\pacotes"
$files = "$target\pacote"
if (Test-Path $files) { Remove-Item $files -Recurse }
New-Item -ItemType Directory -Force $out, $files | Out-Null
Copy-Item "$target\release\CODRAR.exe", 'README.md', 'README.pt-BR.md', 'MANUAL.md', 'MANUAL.pt-BR.md', 'THIRD-PARTY.txt' $files
Copy-Item LICENSE "$files\LICENSE.txt"

Copy-Item "$target\release\codrar-cli.exe" $files
$zip = "$out\CODRAR-$version-windows-x64.zip"
Compress-Archive "$files\*" $zip -Force
Remove-Item "$files\codrar-cli.exe"

Copy-Item "$target\release\Desinstalar.exe" $files
$env:CODRAR_ARQUIVOS = $files
try { Invoke-Cargo build --release --locked --config $config -p codrar-instalador --bin CODRAR-Setup }
finally { Remove-Item Env:CODRAR_ARQUIVOS }
$setup = "$out\CODRAR-Setup-$version.exe"
Copy-Item "$target\release\CODRAR-Setup.exe" $setup

$sums = Get-Item $zip, $setup | ForEach-Object { "$((Get-FileHash $_).Hash.ToLower())  $($_.Name)" }
[IO.File]::WriteAllText("$out\SHA256SUMS.txt", ($sums -join "`n") + "`n")
$sums
