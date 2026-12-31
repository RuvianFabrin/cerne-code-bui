# Monta em target\pacotes o .exe solto e o instalador. Precisa do Rust, do Visual Studio (C++), do LLVM e do Inno Setup 6.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\.."
$versao = [regex]::Match((Get-Content -Raw Cargo.toml), '(?m)^version = "(.+?)"').Groups[1].Value
$saida = "target\pacotes"
New-Item -ItemType Directory -Force $saida | Out-Null
cargo build --release --locked
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$exe = "$saida\cerne-code-bui-$versao-windows-x64.exe"
Copy-Item target\release\cerne-code-bui.exe $exe -Force
$inno = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $inno) { throw 'Inno Setup 6 não encontrado (winget install JRSoftware.InnoSetup)' }
& $inno /Qp "/DVersao=$versao" empacotar\windows\instalador.iss
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Get-ChildItem $saida
