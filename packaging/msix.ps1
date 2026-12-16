# Assemble le paquet MSIX du Microsoft Store à partir de l'exécutable compilé.
#
#   powershell -File packaging/msix.ps1 [-Exe target/release/lecteur-pdf.exe] [-Sortie lecteur-pdf.msix]
#
# Nécessite le SDK Windows (makeappx.exe et makepri.exe), présent sur les
# machines de GitHub Actions. Le paquet n'est pas signé : le Store le signe
# lui-même après validation.

param(
    [string]$Exe = "target/release/lecteur-pdf.exe",
    [string]$Sortie = "lecteur-pdf.msix"
)
$ErrorActionPreference = "Stop"
$racine = Split-Path $PSScriptRoot -Parent

# Version du Store : quatre nombres, le dernier toujours à 0.
$cargo = Get-Content (Join-Path $racine "Cargo.toml") -Raw
if ($cargo -notmatch '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"') { throw "version introuvable dans Cargo.toml" }
$version = "$($Matches[1]).$($Matches[2]).$($Matches[3]).0"

# Outils du SDK Windows : la version la plus récente installée.
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64" -Directory |
    Sort-Object { [version]$_.Parent.Name } |
    Where-Object { Test-Path (Join-Path $_.FullName "makeappx.exe") } |
    Select-Object -Last 1
if (-not $sdk) { throw "SDK Windows introuvable (makeappx.exe)" }
$makeappx = Join-Path $sdk.FullName "makeappx.exe"
$makepri = Join-Path $sdk.FullName "makepri.exe"

# Dossier du paquet : exécutable, logos, manifeste.
$dossier = Join-Path ([IO.Path]::GetTempPath()) "lecteur-pdf-msix"
if (Test-Path $dossier) { Remove-Item $dossier -Recurse -Force }
New-Item -ItemType Directory (Join-Path $dossier "Assets") | Out-Null
Copy-Item $Exe (Join-Path $dossier "lecteur-pdf.exe")
Copy-Item (Join-Path $PSScriptRoot "Assets\*.png") (Join-Path $dossier "Assets")
(Get-Content (Join-Path $PSScriptRoot "AppxManifest.xml") -Raw -Encoding UTF8).Replace("__VERSION__", $version) |
    Set-Content (Join-Path $dossier "AppxManifest.xml") -Encoding UTF8 -NoNewline

# Index des ressources : permet à Windows de choisir le logo adapté à
# l'échelle d'affichage (scale-100, -200, -400) et à la taille demandée.
$config = Join-Path ([IO.Path]::GetTempPath()) "lecteur-pdf-priconfig.xml"
& $makepri createconfig /cf $config /dq fr-FR /pv 10.0.0 /o
if ($LASTEXITCODE) { throw "makepri createconfig a échoué" }
& $makepri new /pr $dossier /cf $config /mn (Join-Path $dossier "AppxManifest.xml") /of (Join-Path $dossier "resources.pri") /o
if ($LASTEXITCODE) { throw "makepri new a échoué" }

& $makeappx pack /d $dossier /p $Sortie /o
if ($LASTEXITCODE) { throw "makeappx pack a échoué" }
Write-Host "Paquet $Sortie (version $version) prêt."
