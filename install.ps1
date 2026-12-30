# Installs ytmcli, YouTube Music in your terminal, on Windows for the current user:
#
#   irm https://raw.githubusercontent.com/arcphysx/ytmcli/main/install.ps1 | iex
#
# It checks the download and puts it here, without administrator rights:
#
#   %LOCALAPPDATA%\Programs\ytmcli\<version>\      one folder per version
#   %LOCALAPPDATA%\Programs\ytmcli\current         link to the version in use, on your PATH
#
# ytmcli updates itself inside the same folders. `ytm uninstall` removes them and
# everything else that ytmcli has stored. install.sh does the same for macOS and Linux.

# Everything is in one block, so half a download of this script does nothing, and
# nothing of it stays in the terminal.
& {
    $ErrorActionPreference = 'Stop'
    # The progress bar of Windows PowerShell makes downloads many times slower.
    $ProgressPreference = 'SilentlyContinue'

    $releases = if ($env:YTMCLI_RELEASES) { $env:YTMCLI_RELEASES } else { 'https://github.com/arcphysx/ytmcli/releases' }
    $folder = "$env:LOCALAPPDATA\Programs\ytmcli"
    $work = "$folder\.install.$PID"
    $archive = 'ytmcli-windows-x64.tar.gz'

    # Get-Release <file of the releases page> <where to put it>
    function Get-Release($name, $file) {
        try { Invoke-WebRequest -UseBasicParsing -Uri "$releases/$name" -OutFile $file }
        catch { throw "$releases/$name can't be downloaded: $($_.Exception.Message)" }
    }

    function Test-Computer {
        if ($env:OS -ne 'Windows_NT') { throw 'this is only for Windows. There is install.sh for macOS and Linux.' }
        $processor = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
        $build = [Environment]::OSVersion.Version.Build
        # ARM processors run the same programs, but only Windows 11 can translate them.
        if ($processor -eq 'ARM64') { if ($build -lt 22000) { throw 'on an ARM processor, it needs Windows 11.' } }
        elseif ($processor -ne 'AMD64') { throw "there is no version for $processor processors." }
        # Older ones lack the kind of connection between the player and its engine.
        if ($build -lt 17134) { throw 'it needs Windows 10 (version 1803 or newer) or Windows 11.' }
    }

    # Downloads a version, checks it and makes its folder.
    function Install-Version($version, $target) {
        Get-Release "download/v$version/SHA256SUMS" "$work\sums"
        $name = [regex]::Escape($archive)
        $line = Get-Content "$work\sums" | Where-Object { $_ -match "^[0-9a-f]{64} [ *]$name\z" } | Select-Object -First 1
        if (-not $line) { throw "version $version is not available for Windows." }
        Get-Release "download/v$version/$archive" "$work\$archive"
        $bytes = [Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes("$work\$archive"))
        $hash = [BitConverter]::ToString($bytes).Replace('-', '')
        if ($hash -ne $line.Substring(0, 64)) { throw 'the download is damaged. Please try again.' }

        # From inside the folder, because tar does not understand every name of a user.
        Push-Location $work
        try { & "$env:SystemRoot\System32\tar.exe" -xf $archive } finally { Pop-Location }
        if ($LASTEXITCODE -ne 0) { throw "the download can't be unpacked." }
        try { $answer = & "$work\ytmcli\ytm.exe" -V }
        catch { throw "Windows does not let it run: $($_.Exception.Message)" }
        if ($answer -ne "ytmcli $version") { throw 'it does not run on this computer.' }

        # Without its program, it is only a part of an earlier attempt.
        if (Test-Path -LiteralPath $target) { Remove-Item -LiteralPath $target -Recurse -Force }
        foreach ($attempt in 1..30) {
            try { [IO.Directory]::Move("$work\ytmcli", $target); break }
            # A virus scanner may still look at the new files.
            catch { if ($attempt -eq 30) { throw }; Start-Sleep -Milliseconds 500 }
        }
    }

    # Everybody can make this kind of link. Deleting one leaves its target alone.
    function Set-Current($target) {
        $link = "$folder\.link"
        if ([IO.Directory]::Exists($link)) { [IO.Directory]::Delete($link) }
        New-Item -ItemType Junction -Path $link -Value $target | Out-Null
        if ([IO.Directory]::Exists("$folder\current")) { [IO.Directory]::Delete("$folder\current") }
        [IO.Directory]::Move($link, "$folder\current")
    }

    # Lets new terminals find ytm, and this one too.
    function Add-ToPath($entry) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        # Other entries may contain variables, which have to stay as they are.
        $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        if ($path.Split(';') -notcontains $entry) {
            $kind = if ($path) { $key.GetValueKind('Path') } else { 'ExpandString' }
            $all = @($path.TrimEnd(';'), $entry) | Where-Object { $_ }
            $key.SetValue('Path', ($all -join ';'), $kind)
            # Windows only tells the other programs about it when a variable changes this way.
            [Environment]::SetEnvironmentVariable('YTMCLI_INSTALLED', '1', 'User')
            [Environment]::SetEnvironmentVariable('YTMCLI_INSTALLED', [NullString]::Value, 'User')
        }
        $key.Close()
        if ($env:Path.Split(';') -notcontains $entry) { $env:Path = $env:Path.TrimEnd(';') + ";$entry" }
    }

    $problem = $null
    try {
        Test-Computer
        New-Item -ItemType Directory -Force -Path $work | Out-Null
        Get-Release 'latest/download/VERSION' "$work\version"
        $version = (Get-Content -Raw "$work\version").Trim()
        # It becomes a folder name, so it has to look like 1.2.3.
        if ($version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'the release has an unknown version.' }

        if (Test-Path -LiteralPath "$folder\$version\ytm.exe") { Write-Host "ytmcli $version is already here." }
        else {
            Write-Host "Downloading ytmcli $version for Windows..."
            Install-Version $version "$folder\$version"
        }
        Set-Current "$folder\$version"
        Add-ToPath "$folder\current"

        Write-Host ''
        Write-Host "ytmcli $version is installed. Start it with: ytm"
    }
    catch { $problem = $_.Exception.Message }
    finally { if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue } }

    if ($problem) {
        Write-Host "ytmcli: $problem" -ForegroundColor Red
        # Without a file, this would close the user's terminal.
        if ($PSCommandPath) { exit 1 }
    }
}
