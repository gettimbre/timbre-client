# Install a prebuilt Timbre desktop client on Windows x64 (PowerShell 5.1 or 7):
#
#   irm https://raw.githubusercontent.com/gettimbre/timbre-client/main/install.ps1 | iex
#
# $env:GITHUB_TOKEN, $env:GH_TOKEN
#                       optional; only sent to the GitHub API, to lift its
#                       anonymous rate limit when looking up the latest release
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
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/gettimbre/timbre-client/main/install.ps1))) -NoShortcut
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

    function Get-Url([string]$Uri, [string]$OutFile) {
        try {
            Invoke-WebRequest -UseBasicParsing -Uri $Uri -OutFile $OutFile
        } catch {
            $code = 0
            if ($_.Exception.Response) { $code = [int]$_.Exception.Response.StatusCode }
            if ($code -eq 404) { throw "timbre install: $Uri does not exist (HTTP 404); check `$env:TIMBRE_VERSION" }
            throw "timbre install: could not download $Uri ($_)"
        }
    }

    # The API answer can hit the anonymous rate limit, so the redirect of
    # /releases/latest is the fallback.
    function Get-LatestTag {
        $headers = @{ Accept = 'application/vnd.github+json' }
        if ($token) { $headers.Authorization = "Bearer $token" }
        try {
            $tag = (Invoke-RestMethod -UseBasicParsing -Uri "$api/releases/latest" -Headers $headers).tag_name
            if ($tag) { return $tag }
        } catch {
            Write-Verbose "GitHub API lookup failed ($_); trying the releases/latest redirect"
        }
        try {
            $answer = Invoke-WebRequest -UseBasicParsing -Method Head -Uri "https://github.com/$repo/releases/latest"
            # 5.1 keeps the final address on the response, 7 on the request.
            $final = if ($answer.BaseResponse.ResponseUri) { $answer.BaseResponse.ResponseUri } else { $answer.BaseResponse.RequestMessage.RequestUri }
            $path = [string]$final.AbsolutePath
            if ($path -match '/releases/tag/([^/]+)$') { return $Matches[1] }
        } catch {
            Write-Verbose "releases/latest redirect failed ($_)"
        }
        return $null
    }

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("timbre-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        $version = $env:TIMBRE_VERSION
        if ($version -and -not $version.StartsWith('v')) { $version = "v$version" }
        if (-not $version) {
            $version = Get-LatestTag
            if (-not $version) { throw "timbre install: could not find the latest release of $repo" }
        }
        $base = $env:TIMBRE_BASE_URL
        if (-not $base) { $base = "https://github.com/$repo/releases/download/$version" }

        function Get-Asset([string]$Name) {
            $out = Join-Path $tmp $Name
            Get-Url "$base/$Name" $out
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
        $dest = Join-Path $dir 'timbre-desktop.exe'
        $staged = "$dest.new"
        $backup = "$dest.old"
        Copy-Item -Force -Path $exe -Destination $staged
        if (Test-Path $backup) { Remove-Item -Force -Path $backup -ErrorAction SilentlyContinue }
        if (Test-Path $dest) { Move-Item -Force -Path $dest -Destination $backup }
        Move-Item -Force -Path $staged -Destination $dest
        Remove-Item -Force -Path $backup -ErrorAction SilentlyContinue
        Write-Host "Installed $dest"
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
