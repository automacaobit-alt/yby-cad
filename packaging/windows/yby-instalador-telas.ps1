<#
  Passa pelo assistente do instalador do YBY CAD como uma pessoa faria (instalar, abrir o programa
  e remover) e guarda uma foto e os textos de cada tela. Instala de verdade: use so numa maquina
  de teste.

    ./packaging/windows/yby-instalador-telas.ps1 -Msi YBY-CAD-instalador.msi -Saida telas
#>
param(
  [Parameter(Mandatory)][string]$Msi,
  [Parameter(Mandatory)][string]$Saida
)
$ErrorActionPreference = 'Stop'
$Msi = (Resolve-Path $Msi).Path
New-Item -ItemType Directory -Force $Saida | Out-Null
$Saida = (Resolve-Path $Saida).Path
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class Tela {
  delegate bool Cada(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumWindows(Cada c, IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, Cada c, IntPtr p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  static string Classe(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static string Texto(IntPtr h) { var s = new StringBuilder(2048); GetWindowText(h, s, 2048); return s.ToString(); }
  // As janelas do Windows Installer, da frente para tras.
  public static List<IntPtr> Janelas() {
    var r = new List<IntPtr>();
    EnumWindows((h, p) => { if (IsWindowVisible(h) && Classe(h) == "MsiDialogCloseClass") r.Add(h); return true; }, IntPtr.Zero);
    return r;
  }
  public static List<IntPtr> Partes(IntPtr j) {
    var r = new List<IntPtr>();
    EnumChildWindows(j, (h, p) => { if (IsWindowVisible(h) && Texto(h) != "") r.Add(h); return true; }, IntPtr.Zero);
    return r;
  }
  public static bool Botao(IntPtr h) { return Classe(h) == "Button" && IsWindowEnabled(h); }
  public static void Clicar(IntPtr h) { PostMessage(h, 0x00F5, IntPtr.Zero, IntPtr.Zero); }
}
'@

$script:n = 0
function Foto([string]$nome) {
  $script:n++
  $r = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $b = [Drawing.Bitmap]::new($r.Width, $r.Height)
  $g = [Drawing.Graphics]::FromImage($b)
  $g.CopyFromScreen($r.Location, [Drawing.Point]::Empty, $r.Size)
  $b.Save((Join-Path $Saida ('{0:00}-{1}.png' -f $script:n, $nome)))
  $g.Dispose(); $b.Dispose()
}

# Espera a tela que tem um botao com esse texto, fotografa e devolve o botao.
function Esperar([string]$nome, [string]$botao, [int]$segundos = 40) {
  $fim = (Get-Date).AddSeconds($segundos)
  while ((Get-Date) -lt $fim) {
    foreach ($j in [Tela]::Janelas()) {
      $partes = [Tela]::Partes($j)
      $achado = $partes | Where-Object { [Tela]::Botao($_) -and ([Tela]::Texto($_) -replace '&', '') -match $botao } | Select-Object -First 1
      if ($achado) {
        [void][Tela]::SetForegroundWindow($j)
        Start-Sleep -Milliseconds 700
        Foto $nome
        Write-Host "== $nome | $([Tela]::Texto($j))"
        foreach ($p in $partes) { Write-Host "   $([Tela]::Texto($p))" }
        return $achado
      }
    }
    Start-Sleep -Milliseconds 200
  }
  Foto "$nome-nao-apareceu"
  foreach ($j in [Tela]::Janelas()) { foreach ($p in [Tela]::Partes($j)) { Write-Host "   na tela: $([Tela]::Texto($p))" } }
  throw "a tela '$nome' nao apareceu"
}

$casa = Join-Path $env:LOCALAPPDATA 'Programs\YBY CAD'
$avancar = '^(Avan.ar|Pr.xim[oa]|Next)'
$concluir = '^(Concluir|Finish)'

# As pastas de um SolidCraft que a pessoa tambem tenha: o YBY CAD nao pode mexer nelas.
$vizinho = @((Join-Path $env:APPDATA 'SolidCraft'), (Join-Path $env:LOCALAPPDATA 'SolidCraft'))
foreach ($v in $vizinho) {
  if (Test-Path $v) { throw "esta maquina ja tem $v" }
  New-Item -ItemType Directory (Join-Path $v 'data') | Out-Null
  Set-Content (Join-Path $v 'data/app.ron') 'do vizinho'
}
# Nomes, conteudo e a hora em que cada arquivo foi gravado (a hora de uma pasta o Windows atualiza depois).
function Vizinho {
  ($vizinho | Get-ChildItem -Recurse -Force | Sort-Object FullName | ForEach-Object {
      if ($_.PSIsContainer) { $_.FullName } else { "$($_.FullName) $((Get-FileHash $_.FullName).Hash) $([IO.File]::GetLastWriteTimeUtc($_.FullName).Ticks)" }
    }) -join "`n"
}
Start-Sleep 1
$antes = Vizinho

$p = Start-Process msiexec -ArgumentList '/i', "`"$Msi`"" -PassThru
[Tela]::Clicar((Esperar 'boas-vindas' $avancar))
[void](Esperar 'pasta' '^(Alterar|Procurar|Change)')
[Tela]::Clicar((Esperar 'pasta-cancelar' '^(Cancelar|Cancel)$'))
[Tela]::Clicar((Esperar 'quer-cancelar' '^(N.o|No)$'))
Start-Sleep 1
[Tela]::Clicar((Esperar 'pasta-de-novo' $avancar))
[Tela]::Clicar((Esperar 'pronto' '^(Instalar|Install)'))
Start-Sleep 2
Foto 'instalando'
[Tela]::Clicar((Esperar 'fim' $concluir 180))
if (-not $p.WaitForExit(30000)) { throw 'o assistente nao fechou' }
Write-Host "instalar: saida $($p.ExitCode)"

# A caixa "Abrir o YBY CAD" vem marcada.
Start-Sleep 25
Foto 'programa-aberto'
$app = Get-Process ybycad -ErrorAction SilentlyContinue
if (-not $app) { throw 'o programa nao abriu' }
Write-Host "o programa abriu: $($app.MainWindowTitle)"
# Fecha como a pessoa fecharia, para ele guardar as configuracoes.
[void]$app.CloseMainWindow()
if (-not $app.WaitForExit(20000)) { $app | Stop-Process -Force; $app | Wait-Process -Timeout 20 }
$depois = Vizinho
if ($depois -ne $antes) { Write-Host "antes:`n$antes`ndepois:`n$depois"; throw 'o YBY CAD mexeu nas pastas do SolidCraft' }
$suas = @((Join-Path $env:APPDATA 'YBY CAD'), (Join-Path $env:LOCALAPPDATA 'YBY CAD')) | Where-Object { Test-Path $_ } | Get-ChildItem -Recurse -Force -File
if (-not ($suas | Where-Object Name -eq 'app.ron')) { throw 'o YBY CAD nao guardou as configuracoes na pasta dele' }
Write-Host 'ok: as pastas do SolidCraft ficaram como estavam; as do YBY CAD:'
$suas | ForEach-Object { Write-Host "   $($_.FullName)" }

$p = Start-Process msiexec -ArgumentList '/i', "`"$Msi`"" -PassThru
[Tela]::Clicar((Esperar 'manutencao' $avancar))
[Tela]::Clicar((Esperar 'mudar-reparar-remover' '^(Remover|Remove)'))
# A tela anterior tambem tem um botao Remover: espera ela sair.
Start-Sleep 3
[Tela]::Clicar((Esperar 'pronto-para-remover' '^(Remover|Remove)$'))
[Tela]::Clicar((Esperar 'removido' $concluir 120))
if (-not $p.WaitForExit(30000)) { throw 'o assistente nao fechou' }
if (Test-Path $casa) { throw 'a pasta do programa ficou' }
Write-Host 'o programa foi removido'
