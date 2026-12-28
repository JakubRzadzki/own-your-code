# Installs own-your-code: downloads the program, checks it and opens its menu.
#
#   irm https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.ps1 | iex
#
# To give the program words instead of opening the menu:
#
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.ps1))) install --yes
#
# It writes only to .own-your-code in your home folder and to a temporary folder. To download from
# somewhere else, set OWN_YOUR_CODE_DOWNLOAD to an address (http://, https://, file://) or to a folder.
#
# Rules for this file: it runs inside the user's own window, so no "exit", which would close it.
# It has to work in Windows PowerShell 5.1, which comes with Windows, and in PowerShell 7.
# Only plain ASCII, because the two do not agree on how to read anything else.

function Install-OwnYourCode {
    $ErrorActionPreference = 'Stop'
    # Windows PowerShell needs longer to draw its progress bar than to download.
    $ProgressPreference = 'SilentlyContinue'

    if ($env:OS -ne 'Windows_NT') {
        throw 'On Linux and macOS, run this line in a terminal instead: curl -fsSL https://raw.githubusercontent.com/JakubRzadzki/own-your-code/main/install.sh | sh'
    }
    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'There is no program for 32-bit Windows. The skills work without it, only the commit reminder does not: npx skills add JakubRzadzki/own-your-code'
    }
    if (-not $env:USERPROFILE) {
        throw 'USERPROFILE is not set, so there is no home folder to install into.'
    }

    $repository = 'https://github.com/JakubRzadzki/own-your-code'
    $base = "$repository/releases/latest/download"
    if ($env:OWN_YOUR_CODE_DOWNLOAD) { $base = $env:OWN_YOUR_CODE_DOWNLOAD }
    # Windows on ARM runs this one too.
    $archive = 'own-your-code-x86_64-pc-windows-msvc.zip'

    $bin = Join-Path $env:USERPROFILE '.own-your-code\bin'
    $program = Join-Path $bin 'own-your-code.exe'
    $new = Join-Path $bin 'own-your-code.new.exe'
    $random = [IO.Path]::GetRandomFileName()
    $old = Join-Path $bin "own-your-code.old.$random.exe"
    $temp = Join-Path ([IO.Path]::GetTempPath()) "own-your-code.$random"

    # Old computers do not offer TLS 1.2 by themselves, and GitHub accepts nothing older.
    $protocols = [Net.ServicePointManager]::SecurityProtocol
    [Net.ServicePointManager]::SecurityProtocol = $protocols -bor [Net.SecurityProtocolType]::Tls12

    try {
        New-Item -ItemType Directory -Path $temp | Out-Null
        Write-Host "Downloading $archive"
        foreach ($name in $archive, 'SHA256SUMS') {
            $from = "$base/$name"
            $to = Join-Path $temp $name
            try {
                if ($from -match '^https?://') {
                    # A connection can break. An answer like 404 stays the same, so it counts at once.
                    for ($try = 1; $true; $try++) {
                        try {
                            Invoke-WebRequest -UseBasicParsing -Uri $from -OutFile $to
                            break
                        } catch {
                            if ($try -ge 3 -or $_.Exception.Response) { throw }
                            Start-Sleep -Seconds 1
                        }
                    }
                } else {
                    if ($from -match '^file://') { $from = ([uri]$from).LocalPath }
                    Copy-Item -LiteralPath $from -Destination $to
                }
            } catch {
                throw "Cannot download $from ($($_.Exception.Message)) Is this computer online, and is there space on its disk? Error 404 means that there is no release for it yet. See $repository/releases"
            }
        }

        # .NET does the next two jobs, not Get-FileHash and Expand-Archive. Those two are scripts
        # that come with PowerShell, and the settings of some computers keep scripts from loading.
        $zip = Join-Path $temp $archive
        $sha256 = [Security.Cryptography.SHA256]::Create()
        $actual = [BitConverter]::ToString($sha256.ComputeHash([IO.File]::ReadAllBytes($zip))) -replace '-'
        $line = Get-Content -LiteralPath (Join-Path $temp 'SHA256SUMS') | Where-Object { $_ -like "* $archive" }
        # -ne does not care about upper and lower case.
        if ("$line".Split(' ')[0] -ne $actual) {
            throw "The checksum of $archive is wrong, so nothing was installed. Try again in a few minutes."
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, $temp)

        New-Item -ItemType Directory -Force -Path $bin | Out-Null
        Copy-Item -LiteralPath (Join-Path $temp 'own-your-code.exe') -Destination $new
        $version = & $new --version
        if ($LASTEXITCODE -ne 0) {
            throw 'The downloaded program does not start on this computer, so nothing was installed.'
        }

        # Windows does not overwrite or delete a program that is running, but it does rename it.
        # So the old one steps aside. If it is still running, the next update deletes it.
        if (Test-Path -LiteralPath $program) { Move-Item -LiteralPath $program -Destination $old }
        try {
            # It ran a moment ago, and an antivirus may still be reading it. That takes seconds.
            for ($try = 1; $true; $try++) {
                try {
                    Move-Item -LiteralPath $new -Destination $program
                    break
                } catch {
                    if ($try -ge 20) { throw }
                    Start-Sleep -Milliseconds 500
                }
            }
        } catch {
            if (Test-Path -LiteralPath $old) { Move-Item -LiteralPath $old -Destination $program }
            throw
        }
        Get-ChildItem -LiteralPath $bin -Filter 'own-your-code.old.*' | Remove-Item -Force -ErrorAction SilentlyContinue
        Write-Host "Installed $version in $bin"
    } finally {
        [Net.ServicePointManager]::SecurityProtocol = $protocols
        Remove-Item -LiteralPath $temp, $new -Recurse -Force -ErrorAction SilentlyContinue
    }

    if ($args.Count -gt 0) {
        # PowerShell makes a list of kiro,claude. The program wants it back as one word.
        $words = @($args | ForEach-Object { $_ -join ',' })
        & $program @words
        if ($LASTEXITCODE -ne 0) { throw "own-your-code ended with code $LASTEXITCODE." }
    } elseif ([Console]::IsInputRedirected) {
        Write-Host ''
        Write-Host 'There is no terminal for the menu here. To install without questions, run:'
        Write-Host ''
        Write-Host '  & "$env:USERPROFILE\.own-your-code\bin\own-your-code.exe" install --yes'
    } else {
        & $program
    }

    # After "uninstall" there is nothing left to start.
    $path = "$env:PATH;" + [Environment]::GetEnvironmentVariable('PATH', 'User')
    if ((Test-Path -LiteralPath $program) -and ($path -split ';') -notcontains $bin) {
        Write-Host ''
        Write-Host 'To start it as own-your-code, run this line once and open a new terminal:'
        Write-Host ''
        # The Path can hold names like %JAVA_HOME%. Only the registry gives them back as names, and
        # not as what they stand for now. The last part tells Windows that something has changed.
        Write-Host '  Set-ItemProperty HKCU:\Environment Path (((Get-Item HKCU:\Environment).GetValue("Path", "", "DoNotExpandEnvironmentNames").TrimEnd(";") + ";%USERPROFILE%\.own-your-code\bin").TrimStart(";")) -Type ExpandString; [Environment]::SetEnvironmentVariable("OWN_YOUR_CODE", $null, "User")'
    }
}

Install-OwnYourCode @args
