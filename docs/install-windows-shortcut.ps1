<#
.SYNOPSIS
    Install or update the Windows Start Menu shortcut for Timbre.
.DESCRIPTION
    Creates %APPDATA%\Microsoft\Windows\Start Menu\Programs\Timbre.lnk pointing
    to the release timbre-desktop.exe binary with its embedded multi-size icon.
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File docs\install-windows-shortcut.ps1
#>
[CmdletBinding()]
param(
    [string]$ExePath
)

$ErrorActionPreference = "Stop"

if (-not $ExePath) {
    $repoRoot = Split-Path -Parent $PSScriptRoot
    $ExePath = Join-Path $repoRoot "target\release\timbre-desktop.exe"
}

$resolvedExe = (Resolve-Path -LiteralPath $ExePath).Path
$programsDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$shortcutPath = Join-Path $programsDir "Timbre.lnk"

$shell = New-Object -ComObject WScript.Shell
$lnk = $shell.CreateShortcut($shortcutPath)
$lnk.TargetPath = $resolvedExe
$lnk.WorkingDirectory = Split-Path -Parent $resolvedExe
$lnk.IconLocation = "$resolvedExe,0"
$lnk.Description = "Timbre Music Player"
$lnk.Save()

Write-Output "Installed Start Menu shortcut: $shortcutPath -> $resolvedExe"
