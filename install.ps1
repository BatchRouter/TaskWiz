[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string] $Tag,
    [switch] $NoPath
)

$ErrorActionPreference = 'Stop'
if ($Tag -cnotmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z') {
    throw 'Usage: .\install.ps1 vMAJOR.MINOR.PATCH'
}
$target = switch ($env:PROCESSOR_ARCHITECTURE) {
    'AMD64' { 'x86_64-pc-windows-msvc' }
    'ARM64' { 'aarch64-pc-windows-msvc' }
}
if ($env:OS -ne 'Windows_NT' -or $env:PROCESSOR_ARCHITEW6432 -or !$target) {
    throw 'TaskWiz requires 64-bit PowerShell on Windows for this installer.'
}

$version = $Tag.Substring(1)
$archive = "taskwiz-$version-$target.zip"
$release = "https://github.com/BatchRouter/TaskWiz/releases/download/$Tag"
$directory = Join-Path $env:LOCALAPPDATA 'TaskWiz'
$scratch = Join-Path ([IO.Path]::GetTempPath()) ('taskwiz-install-' + [Guid]::NewGuid().ToString('N'))
$transaction = $null
$installLock = $null
$keepTransaction = $false

function Receive-ReleaseFile([string] $Url, [string] $Path) {
    curl.exe -q --proto '=https' --proto-redir '=https' --fail --silent --show-error `
        --location --retry 3 --output $Path $Url
    if ($LASTEXITCODE -ne 0) {
        throw "Could not download $Url"
    }
}

function Get-ArchiveDigest([string] $Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        $sha256 = [Security.Cryptography.SHA256]::Create()
        try {
            [BitConverter]::ToString($sha256.ComputeHash($stream)).Replace('-', '')
        } finally {
            $sha256.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
}

New-Item -ItemType Directory -Path $scratch | Out-Null
try {
    $checksums = Join-Path $scratch 'SHA256SUMS'
    Receive-ReleaseFile "$release/SHA256SUMS" $checksums
    $name = [regex]::Escape($archive)
    $records = @(Select-String -CaseSensitive -LiteralPath $checksums -Pattern "[ \t]+$name\z")
    if ($records.Count -ne 1 -or $records[0].Line -cnotmatch "\A([0-9a-f]{64})[ \t]+$name\z") {
        throw "Invalid or missing checksum for $archive."
    }
    $digest = $Matches[1]
    $download = Join-Path $scratch $archive
    Receive-ReleaseFile "$release/$archive" $download
    if ((Get-ArchiveDigest $download) -ne $digest) {
        throw "Checksum mismatch for $archive."
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($download, $scratch)
    $commands = @('twz', 'taskwiz')
    foreach ($name in $commands) {
        $binary = Join-Path $scratch "$name.exe"
        $reported = & $binary --version
        if ($LASTEXITCODE -ne 0 -or $reported -cne "taskwiz $version") {
            throw "The downloaded $name.exe did not report taskwiz $version."
        }
        if ([IO.Directory]::Exists((Join-Path $directory "$name.exe"))) {
            throw "The installation destination $directory\$name.exe is a directory."
        }
    }

    New-Item -ItemType Directory -Path $directory -Force | Out-Null
    $lockFile = Join-Path $directory '.install.lock'
    $installLock = [IO.File]::Open($lockFile, 'OpenOrCreate', 'ReadWrite', 'None')
    $transaction = Join-Path $directory ('.install-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $transaction | Out-Null
    foreach ($name in $commands) {
        Copy-Item -LiteralPath (Join-Path $scratch "$name.exe") -Destination $transaction
    }
    $updated = @()
    try {
        foreach ($name in $commands) {
            $destination = Join-Path $directory "$name.exe"
            $staged = Join-Path $transaction "$name.exe"
            $backup = Join-Path $transaction "$name.bak"
            if ([IO.File]::Exists($destination)) {
                [IO.File]::Replace($staged, $destination, $backup)
            } else {
                [IO.File]::Move($staged, $destination)
            }
            $updated += $name
        }
    } catch {
        $installError = $_
        foreach ($name in $updated) {
            $destination = Join-Path $directory "$name.exe"
            $backup = Join-Path $transaction "$name.bak"
            try {
                if ([IO.File]::Exists($backup)) {
                    [IO.File]::Replace($backup, $destination, [NullString]::Value)
                } else {
                    [IO.File]::Delete($destination)
                }
            } catch {
                $keepTransaction = $true
                Write-Warning "Could not restore $destination. Installer files remain in $transaction. $_"
            }
        }
        throw $installError
    }
    foreach ($name in $commands) {
        Write-Output "Installed $(Join-Path $directory "$name.exe")"
    }

    $startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    New-Item -ItemType Directory -Path $startMenu -Force | Out-Null
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut((Join-Path $startMenu 'TaskWiz.lnk'))
    $shortcut.TargetPath = Join-Path $directory 'twz.exe'
    $shortcut.Arguments = 'desktop'
    $shortcut.WorkingDirectory = $directory
    $shortcut.Description = 'Open TaskWiz'
    $shortcut.WindowStyle = 7
    $shortcut.Save()

    if (!$NoPath) {
        $environment = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
        try {
            $userPath = [string] $environment.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $present = $userPath -split ';' | Where-Object {
                [Environment]::ExpandEnvironmentVariables($_.Trim().Trim('"')).TrimEnd('\') -ieq $directory.TrimEnd('\')
            }
            if (!$present) {
                $newPath = if ($userPath) { "$($userPath.TrimEnd(';'));$directory" } else { $directory }
                $kind = if ($environment.GetValueNames() -icontains 'Path') {
                    $environment.GetValueKind('Path')
                } else {
                    [Microsoft.Win32.RegistryValueKind]::ExpandString
                }
                $environment.SetValue('Path', $newPath, $kind)
            }
        } finally {
            $environment.Dispose()
        }
        if (!$present) {
            Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class TaskWizShell {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr SendMessageTimeout(IntPtr window, uint message, UIntPtr wparam,
        string lparam, uint flags, uint timeout, out UIntPtr result);
}
"@
            $result = [UIntPtr]::Zero
            [TaskWizShell]::SendMessageTimeout([IntPtr]0xffff, 0x001a, [UIntPtr]::Zero,
                'Environment', 2, 1000, [ref]$result) | Out-Null
            Write-Output 'Open a new terminal to use the installed commands.'
        }
    }
} finally {
    try {
        if ($transaction -and !$keepTransaction -and (Test-Path -LiteralPath $transaction)) {
            Remove-Item -LiteralPath $transaction -Recurse -Force
        }
    } finally {
        if ($installLock) { $installLock.Dispose() }
        Remove-Item -LiteralPath $scratch -Recurse -Force
    }
}
