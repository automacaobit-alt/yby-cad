<#
  Faz o instalador do YBY CAD (.msi) a partir do programa ja compilado e, com -Testar, instala,
  atualiza e desinstala nesta maquina, conferindo cada passo. Use -Testar so numa maquina de teste.

    dotnet tool install --global wix --version 5.0.2
    wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2
    ./packaging/windows/yby-instalador.ps1 -Programa solidcraft.exe -Versao 0.1.123 -Saida pasta
#>
param(
  [Parameter(Mandatory)][string]$Programa,
  [Parameter(Mandatory)][string]$Versao,
  [Parameter(Mandatory)][string]$Saida,
  [switch]$Testar
)
$ErrorActionPreference = 'Stop'
$Raiz = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
New-Item -ItemType Directory -Force $Saida | Out-Null
$Saida = (Resolve-Path $Saida).Path
$Trabalho = Join-Path ([IO.Path]::GetTempPath()) "yby-instalador-$PID"

function Confere([bool]$certo, [string]$texto) {
  if (-not $certo) { throw "FALHOU: $texto" }
  Write-Output "ok: $texto"
}

# A biblioteca que a Microsoft deixa distribuir junto (pasta Redist do Visual Studio).
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products * -property installationPath
$dll = Get-ChildItem (Join-Path $vs 'VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT/vcruntime140.dll') | Sort-Object { $_.VersionInfo.FileVersionRaw } | Select-Object -Last 1
if (-not $dll) { throw 'vcruntime140.dll nao foi encontrada na pasta Redist do Visual Studio' }

function Fazer-Msi([string]$exe, [string]$versao, [string]$msi) {
  $pasta = Join-Path $Trabalho $versao
  New-Item -ItemType Directory -Force $pasta | Out-Null
  Copy-Item $exe (Join-Path $pasta 'ybycad.exe')
  Copy-Item $dll.FullName $pasta
  foreach ($f in 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'THIRD-PARTY-LICENSES.txt', 'ATTRIBUTION.md') { Copy-Item (Join-Path $Raiz $f) $pasta }
  $janela = Join-Path $Raiz 'assets/platforms/windows'
  wix build (Join-Path $janela 'yby-cad.wxs') -arch x64 -culture pt-BR -loc (Join-Path $janela 'yby-cad.pt-br.wxl') `
    -ext WixToolset.UI.wixext -ext WixToolset.Util.wixext `
    -d "Version=$versao" -d "BinDir=$pasta" -d "ImagesDir=$janela" `
    -d "IconPath=$(Join-Path $Raiz 'assets/icons/app/windows/exports/solidcraft.ico')" `
    -intermediateFolder (Join-Path $Trabalho "obj-$versao") -pdbtype none -o $msi
  if ($LASTEXITCODE -ne 0) { throw "wix build falhou ($LASTEXITCODE)" }
}

function Msi([string[]]$pedido, [string]$oque) {
  $log = Join-Path $Trabalho 'msi.log'
  $p = Start-Process msiexec -ArgumentList ($pedido + @('/qn', '/norestart', '/l*v', "`"$log`"")) -Wait -PassThru
  if ($p.ExitCode -ne 0) { Get-Content $log -Tail 80; throw "$oque falhou ($($p.ExitCode))" }
  Write-Output "ok: $oque"
}

function Instalados {
  @(Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall' -ErrorAction SilentlyContinue |
      ForEach-Object { Get-ItemProperty $_.PSPath } | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq 'YBY CAD' })
}

$msi = Join-Path $Saida 'YBY-CAD-instalador.msi'
Fazer-Msi (Resolve-Path $Programa).Path $Versao $msi
Write-Output "instalador: $msi ($([math]::Round((Get-Item $msi).Length / 1MB)) MB)"

if ($Testar) {
  Confere ((Instalados).Count -eq 0) 'esta maquina nao tem o YBY CAD'
  # A versao velha e um programa pequeno qualquer: so importa que seja trocado.
  $velho = Join-Path $Trabalho 'velho.msi'
  Fazer-Msi (Join-Path $env:SystemRoot 'System32/where.exe') '0.0.1' $velho
  $casa = Join-Path $env:LOCALAPPDATA 'Programs\YBY CAD'
  $exe = Join-Path $casa 'ybycad.exe'
  $atalhos = @((Join-Path ([Environment]::GetFolderPath('Programs')) 'YBY CAD.lnk'), (Join-Path ([Environment]::GetFolderPath('Desktop')) 'YBY CAD.lnk'))

  Msi @('/i', "`"$velho`"") 'instalar a versao velha'
  Confere (Test-Path $exe) 'o programa foi para a pasta da pessoa'
  Msi @('/i', "`"$msi`"") 'atualizar para a versao nova'
  Confere ((Get-FileHash $exe).Hash -eq (Get-FileHash $Programa).Hash) 'o programa instalado e o novo'
  $um = Instalados
  Confere ($um.Count -eq 1 -and $um[0].DisplayVersion -eq $Versao) "uma so versao na lista de programas, a $Versao"
  foreach ($a in $atalhos) { Confere (Test-Path $a) "atalho $a" }
  Confere ((Get-ItemProperty 'HKCU:\Software\Classes\YBYCAD.Projeto\shell\open\command').'(default)' -like "*$exe*") 'os projetos .sc abrem nele'

  # So com a biblioteca da pasta: o programa tem de comecar e responder sem janela.
  $fala = Join-Path $Trabalho 'fala.txt'
  $p = Start-Process $exe -ArgumentList '--help' -PassThru -RedirectStandardOutput $fala -RedirectStandardError (Join-Path $Trabalho 'erro.txt')
  if (-not $p.WaitForExit(60000)) { $p.Kill(); throw 'FALHOU: o programa instalado nao respondeu em 60 s' }
  Write-Output "ok: o programa instalado comeca (saida $($p.ExitCode))"
  if ($p.ExitCode -lt 0) { throw "FALHOU: o programa caiu ao comecar ($($p.ExitCode))" }

  Msi @('/x', "`"$msi`"") 'desinstalar'
  Confere (-not (Test-Path $casa)) 'a pasta do programa saiu'
  foreach ($a in $atalhos) { Confere (-not (Test-Path $a)) "o atalho saiu: $a" }
  Confere ((Instalados).Count -eq 0 -and -not (Test-Path 'HKCU:\Software\Classes\YBYCAD.Projeto')) 'nada ficou no registro'
}
Remove-Item -Recurse -Force $Trabalho
