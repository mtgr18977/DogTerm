# Digita no DogTerm com teclas de verdade (SendInput) e confere se cada letra
# chegou ao shell (grade do terminal) e se apareceu na imagem desenhada.
param([string]$Exe = "target/release/dogterm.exe", [string]$Saida = "digitacao")

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Threading;

public static class Teclado {
    [StructLayout(LayoutKind.Sequential)]
    struct KEYBDINPUT { public ushort vk; public ushort scan; public uint flags; public uint time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)]
    struct INPUT { public uint type; public KEYBDINPUT ki; public long pad; }
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int left, top, right, bottom; }

    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr LoadKeyboardLayoutW(string id, uint flags);
    [DllImport("user32.dll")] static extern short VkKeyScanExW(char c, IntPtr layout);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyExW(uint code, uint type, IntPtr layout);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out RECT r);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, IntPtr pid);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);

    static IntPtr abnt2;

    // Português (Brasil) ABNT2, que o script deixa como único teclado do Windows.
    // Trocar de fora, com WM_INPUTLANGCHANGEREQUEST, trava a janela no CI.
    public static string Abnt2(IntPtr w) {
        abnt2 = LoadKeyboardLayoutW("00010416", 0);
        return GetKeyboardLayout(GetWindowThreadProcessId(w, IntPtr.Zero)).ToString("X");
    }

    static void Tecla(ushort vk, bool solta) {
        var i = new INPUT[1];
        i[0].type = 1;
        i[0].ki.vk = vk;
        i[0].ki.scan = (ushort)MapVirtualKeyExW(vk, 0, abnt2);
        i[0].ki.flags = (solta ? 2u : 0u) | (vk == 0x25 || vk == 0xA5 ? 1u : 0u);
        if (SendInput(1, i, Marshal.SizeOf(typeof(INPUT))) != 1)
            throw new Exception("SendInput falhou: " + Marshal.GetLastWin32Error());
    }

    public static void Aperta(ushort vk, int pausa) {
        Tecla(vk, false); Tecla(vk, true); Thread.Sleep(pausa);
    }

    static void Letra(char c, int pausa) {
        short s = VkKeyScanExW(c, abnt2);
        if (s == -1) throw new Exception("sem tecla para " + c);
        bool shift = (s & 0x100) != 0, ctrlAlt = (s & 0x600) == 0x600;
        if (shift) Tecla(0xA0, false);
        if (ctrlAlt) Tecla(0xA5, false); // AltGr
        Tecla((ushort)(s & 0xFF), false); Tecla((ushort)(s & 0xFF), true);
        if (ctrlAlt) Tecla(0xA5, true);
        if (shift) Tecla(0xA0, true);
        Thread.Sleep(pausa);
    }

    // Letras acentuadas usam a tecla morta seguida da letra, como numa pessoa digitando.
    public static void Digita(string texto, int pausa) {
        foreach (char c in texto) {
            string d = c.ToString().Normalize(System.Text.NormalizationForm.FormD);
            if (d.Length == 2 && d[1] != '\u0327') {
                Letra(d[1] == '\u0301' ? '\u00B4' : d[1] == '\u0303' ? '~' : d[1] == '\u0302' ? '^' : '`', pausa);
                Letra(d[0], pausa);
            } else if (c == '~' || c == '^' || c == '`') {
                Letra(c, pausa); Aperta(0x20, pausa);
            } else {
                Letra(c, pausa);
            }
        }
    }
}
'@

New-Item -ItemType Directory -Force $Saida | Out-Null
$ps51 = "powershell -NoLogo"
$frase = 'Get-ChildItem -Path C:\Windows -Depth 12345 | Where Length -gt 67890; [int]$x.Nome + "ação" # não é avó, você à ~ ? /'
$casos = @(
  @{ nome = "pwsh7-escuro-100"; modo = "escuro"; escala = "1";    pausa = 8 },
  @{ nome = "pwsh7-claro-125";  modo = "claro";  escala = "1.25"; pausa = 1 },
  @{ nome = "pwsh7-escuro-150"; modo = "escuro"; escala = "1.5";  pausa = 25 },
  @{ nome = "ps51-claro-100";   modo = "claro";  escala = "1";    pausa = 25; cmd = $ps51 },
  @{ nome = "ps51-escuro-125";  modo = "escuro"; escala = "1.25"; pausa = 1;  cmd = $ps51 }
)

# Só o português ABNT2: com o inglês instalado, o Windows volta para ele ao dar foco.
$idiomas = New-WinUserLanguageList pt-BR
$idiomas[0].InputMethodTips.Clear()
$idiomas[0].InputMethodTips.Add("0416:00010416")
Set-WinUserLanguageList $idiomas -Force

# Aquece os shells: a primeira abertura no CI é lenta.
pwsh -NoLogo -Command exit; powershell -NoLogo -Command exit

# Se a janela travar, mostra em que função cada thread está parada.
function Confere-Resposta($p, [string]$etapa) {
  $p.Refresh()
  if ($p.Responding) { return $true }
  Write-Host "::error::a janela parou de responder: $etapa"
  Mostra-Pilhas $p
  return $false
}

function Mostra-Pilhas($p) {
  $cdb = "${env:ProgramFiles(x86)}\Windows Kits\10\Debuggers\x64\cdb.exe"
  if (Test-Path $cdb) {
    Write-Host "::group::pilhas"
    & $cdb -pv -p $p.Id -y (Split-Path (Resolve-Path $Exe)) -lines -c "~*kn 40; qd" | Out-Host
    Write-Host "::endgroup::"
  } else { Write-Host "sem cdb em $cdb" }
}

$falhas = 0
foreach ($c in $casos) {
  $png = Join-Path $PWD "$Saida/$($c.nome).png"
  $argv = @("--modo", $c.modo, "--escala", $c.escala, "--delay", "13000", "--screenshot", "`"$png`"")
  if ($c.cmd) { $argv += @("--command", "`"$($c.cmd)`"") }
  $p = Start-Process -FilePath $Exe -PassThru -ArgumentList $argv
  Start-Sleep 6
  $p.Refresh()
  $w = $p.MainWindowHandle
  [void][Teclado]::SetForegroundWindow($w)
  if (-not (Confere-Resposta $p "ao receber o foco")) { $p.Kill(); exit 1 }
  $layout = [Teclado]::Abnt2($w)
  if ($layout -notlike "*0416") { Write-Host "::error::$($c.nome): o teclado não é o ABNT2 ($layout)"; $falhas++ }
  $foco = [Teclado]::GetForegroundWindow() -eq $w
  [Teclado]::Digita($frase, $c.pausa)
  if (-not (Confere-Resposta $p "ao digitar")) { $p.Kill(); exit 1 }
  Start-Sleep -Milliseconds 800

  # O que está mesmo na tela, para comparar com a captura feita pelo DogTerm.
  $r = New-Object Teclado+RECT
  [void][Teclado]::GetWindowRect($w, [ref]$r)
  $bmp = New-Object Drawing.Bitmap ($r.right - $r.left), ($r.bottom - $r.top)
  $g = [Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.left, $r.top, 0, 0, $bmp.Size)
  $bmp.Save((Join-Path $PWD "$Saida/$($c.nome)-tela.png"))
  $g.Dispose(); $bmp.Dispose()

  if (-not $p.WaitForExit(12000)) {
    $p.Refresh()
    Write-Host "::error::$($c.nome): o DogTerm não terminou (janela '$($p.MainWindowTitle)', respondendo=$($p.Responding), foco=$foco, texto salvo=$(Test-Path ([IO.Path]::ChangeExtension($png, 'txt'))), imagem salva=$(Test-Path $png))"
    Mostra-Pilhas $p
    $p.Kill()
    exit 1
  }
  $arquivos = @("$($c.nome)", "$($c.nome)-tela") | Where-Object { Test-Path "$Saida/$_.png" }
  foreach ($n in $arquivos) {
    Write-Host "::group::$n.png (base64)"
    [Convert]::ToBase64String([IO.File]::ReadAllBytes((Join-Path $PWD "$Saida/$n.png")))
    Write-Host "::endgroup::"
  }
  if (-not (Test-Path ([IO.Path]::ChangeExtension($png, "txt")))) { continue }
  $txt = Get-Content -Raw -Encoding utf8 ([IO.Path]::ChangeExtension($png, "txt"))
  $partes = $txt -split "letras ilegiveis:\r?\n", 2
  $grade = $partes[0] -replace "\r?\n", ""
  $ilegiveis = $partes[1].Trim()
  $chegou = $grade.Contains($frase)
  Write-Host "$($c.nome): layout=$layout foco=$foco texto_completo=$chegou ilegiveis=$(@($ilegiveis -split "`n" | Where-Object { $_ }).Count)"
  if (-not $chegou) { Write-Host "::error::$($c.nome): o texto digitado não chegou inteiro ao shell" }
  if ($ilegiveis) { Write-Host "::error::$($c.nome): há letras na grade que não aparecem na tela" }
  if (-not $chegou -or $ilegiveis) { $falhas++ }

  Write-Host "::group::$($c.nome).txt"; Write-Host $txt; Write-Host "::endgroup::"
}
if ($falhas) { Write-Host "$falhas de $($casos.Count) casos com problema"; exit 1 }
