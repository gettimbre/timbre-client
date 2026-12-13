# Install a prebuilt Timbre desktop client on Windows x64 (PowerShell 5.1 or 7).
# The repository is private, so the script itself needs a token too:
#
#   irm -Headers @{ Authorization = "Bearer $env:GH_TOKEN" } https://raw.githubusercontent.com/gettimbre/timbre-client/main/install.ps1 | iex
#
# $env:GITHUB_TOKEN, $env:GH_TOKEN
#                       a token with read access to gettimbre/timbre-client;
#                       without one an authenticated `gh` CLI is used when present
# $env:TIMBRE_VERSION   release tag to install (default: the latest release)
# $env:TIMBRE_INSTALL_DIR
#                       where the binary goes (default: $env:LOCALAPPDATA\timbre\bin)
# $env:TIMBRE_BASE_URL  a directory holding the archives and SHA256SUMS.txt, used
#                       instead of the release downloads; for testing this script
#                       against a local copy
# $env:TIMBRE_NO_SHORTCUT
#                       set to 1 to skip the Start Menu shortcut, same as
#                       -NoShortcut, which `irm | iex` cannot pass
#
# The install directory is added to the user PATH when it is not there yet, and
# %APPDATA%\Microsoft\Windows\Start Menu\Programs\Timbre.lnk points at the binary.
# To pass -NoShortcut to the piped script:
#
#   & ([scriptblock]::Create((irm -Headers @{ Authorization = "Bearer $env:GH_TOKEN" } https://raw.githubusercontent.com/gettimbre/timbre-client/main/install.ps1))) -NoShortcut
param([switch]$NoShortcut)

# Under `iex` an `exit` would close the caller's shell, so failures throw.
& {
    $ErrorActionPreference = 'Stop'
    # Invoke-WebRequest's progress bar slows 5.1 downloads by an order of magnitude.
    $ProgressPreference = 'SilentlyContinue'
    $repo = 'gettimbre/timbre-client'
    $api = "https://api.github.com/repos/$repo"

    if ($PSVersionTable.PSVersion.Major -lt 6) {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    }
    if (-not [Environment]::Is64BitOperatingSystem) {
        throw "timbre install: no prebuilt binary for 32-bit Windows; build from source: https://github.com/$repo#build-from-source"
    }
    $target = 'x86_64-pc-windows-msvc'

    $token = $env:GITHUB_TOKEN
    if (-not $token) { $token = $env:GH_TOKEN }
    $useGh = $false
    if (-not $token -and (Get-Command gh -ErrorAction SilentlyContinue)) {
        & gh auth status *> $null
        $useGh = ($LASTEXITCODE -eq 0)
    }

    # GitHub answers 404 for a private repository without a token, so 401, 403
    # and 404 all get the token hint.
    function Get-Url([string]$Uri, [string]$OutFile, [string]$Accept = '*/*') {
        $headers = @{ Accept = $Accept }
        if ($token) { $headers.Authorization = "Bearer $token" }
        try {
            Invoke-WebRequest -UseBasicParsing -Uri $Uri -Headers $headers -OutFile $OutFile
        } catch {
            $code = 0
            if ($_.Exception.Response) { $code = [int]$_.Exception.Response.StatusCode }
            if ($code -eq 401 -or $code -eq 403 -or $code -eq 404) {
                throw ("timbre install: GitHub answered $code for ${Uri}: the release does not exist or the request is not authorized. " +
                    "$repo is private: set `$env:GITHUB_TOKEN or `$env:GH_TOKEN to a token with read access to it, or sign in with ``gh auth login``")
            }
            throw "timbre install: could not download $Uri ($_)"
        }
    }

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("timbre-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        function Get-Release([string]$Path) {
            if ($useGh) {
                $json = & gh api "repos/$repo/releases/$Path"
                if ($LASTEXITCODE -ne 0) { throw "timbre install: gh api repos/$repo/releases/$Path failed" }
                return ($json | Out-String | ConvertFrom-Json)
            }
            $file = Join-Path $tmp 'release.json'
            Get-Url "$api/releases/$Path" $file 'application/vnd.github+json'
            return (Get-Content -Raw -Encoding UTF8 -LiteralPath $file | ConvertFrom-Json)
        }

        $version = $env:TIMBRE_VERSION
        if ($version -and -not $version.StartsWith('v')) { $version = "v$version" }
        $release = $null
        if (-not $version) {
            $release = Get-Release 'latest'
            $version = $release.tag_name
            if (-not $version) { throw 'timbre install: no tag_name in the latest release answer' }
        } elseif (-not $env:TIMBRE_BASE_URL -and -not $useGh) {
            $release = Get-Release "tags/$version"
        }

        function Get-Asset([string]$Name) {
            $out = Join-Path $tmp $Name
            if ($env:TIMBRE_BASE_URL) {
                Get-Url "$env:TIMBRE_BASE_URL/$Name" $out
            } elseif ($useGh) {
                & gh release download $version --repo $repo --pattern $Name --dir $tmp --clobber
                if ($LASTEXITCODE -ne 0) { throw "timbre install: gh release download $version $Name failed" }
            } else {
                # Assets of a private release download only from their API URL.
                $asset = $release.assets | Where-Object { $_.name -eq $Name } | Select-Object -First 1
                if (-not $asset) { throw "timbre install: release $version has no asset $Name" }
                Get-Url $asset.url $out 'application/octet-stream'
            }
            return $out
        }

        $archive = "timbre-desktop-$version-$target.zip"
        Write-Host "Downloading $archive"
        $zip = Get-Asset $archive
        $sums = Get-Asset 'SHA256SUMS.txt'

        $expected = $null
        foreach ($line in Get-Content $sums) {
            $fields = $line.Trim() -split '\s+'
            if ($fields.Count -ge 2 -and $fields[1].TrimStart('*') -eq $archive) { $expected = $fields[0].ToLowerInvariant() }
        }
        if (-not $expected) { throw "timbre install: $archive is not listed in SHA256SUMS.txt" }
        $actual = (Get-FileHash -Algorithm SHA256 -Path $zip).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            throw "timbre install: SHA-256 mismatch for ${archive}: expected $expected, got $actual"
        }
        Write-Host 'SHA-256 verified'

        $unpacked = Join-Path $tmp 'unpacked'
        Expand-Archive -Path $zip -DestinationPath $unpacked
        $exe = Join-Path $unpacked 'timbre-desktop.exe'
        if (-not (Test-Path $exe)) { throw 'timbre install: the archive holds no timbre-desktop.exe' }

        $dir = $env:TIMBRE_INSTALL_DIR
        if (-not $dir) { $dir = Join-Path $env:LOCALAPPDATA 'timbre\bin' }
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        Copy-Item -Force -Path $exe -Destination (Join-Path $dir 'timbre-desktop.exe')
        Write-Host "Installed $(Join-Path $dir 'timbre-desktop.exe')"
    } finally {
        Remove-Item -Recurse -Force -Path $tmp -ErrorAction SilentlyContinue
    }

    # Read and write the raw registry value: going through
    # [Environment]::SetEnvironmentVariable stores it as REG_SZ and freezes
    # entries like %USERPROFILE%\bin.
    $key = Get-Item -Path 'HKCU:\Environment'
    $userPath = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    $entries = @($userPath -split ';' | Where-Object { $_ } | ForEach-Object { [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') })
    if ($entries -contains $dir.TrimEnd('\')) {
        Write-Host "$dir is already on the user PATH"
    } else {
        $newPath = if ($userPath.TrimEnd(';')) { $userPath.TrimEnd(';') + ';' + $dir } else { $dir }
        Set-ItemProperty -Path 'HKCU:\Environment' -Name 'Path' -Value $newPath -Type ExpandString
        # Tell running programs the environment changed, so new terminals see it.
        if (-not ('TimbreInstall.Env' -as [type])) {
            Add-Type -Namespace TimbreInstall -Name Env -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@
        }
        $result = [UIntPtr]::Zero
        [void][TimbreInstall.Env]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$result)
        $env:Path = "$env:Path;$dir"
        Write-Host "Added $dir to the user PATH; terminals opened from now on will find timbre-desktop"
    }

    if ($NoShortcut -or $env:TIMBRE_NO_SHORTCUT -in @('1', 'true', 'yes')) {
        Write-Host 'Skipped the Start Menu shortcut'
    } else {
        # The binary is already in place, so a broken shortcut only warns.
        try {
            $exePath = Join-Path $dir 'timbre-desktop.exe'
            $programs = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
            New-Item -ItemType Directory -Force -Path $programs | Out-Null
            $lnkPath = Join-Path $programs 'Timbre.lnk'
            $shell = New-Object -ComObject WScript.Shell
            $lnk = $shell.CreateShortcut($lnkPath)
            $lnk.TargetPath = $exePath
            $lnk.WorkingDirectory = $dir
            $lnk.IconLocation = "$exePath,0"
            $lnk.Description = 'Timbre'
            $lnk.Save()
            [void][Runtime.InteropServices.Marshal]::ReleaseComObject($shell)
            Write-Host "Added the Start Menu shortcut $lnkPath"
        } catch {
            Write-Warning "timbre install: could not create the Start Menu shortcut ($_)"
        }
    }
}
