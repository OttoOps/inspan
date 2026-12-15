<#
.SYNOPSIS
Installs inspan on Windows: the binary, a t3cm.exe copy of it for one release, a per-user logon task that runs it, and the Claude Code, Codex and Antigravity MCP entries. It replaces the t3-codemode task an older release registered.

.DESCRIPTION
By default it downloads the latest release from OttoOps/inspan, checks it against the
release's SHA256SUMS and, with gh signed in, its build provenance. The task runs at logon as
the current user, so no administrator rights are needed.

Then it asks whether to use the Inspan workflow, and on yes runs inspan skills install, which writes
the release's workflow skills and applies their setup steps. Skills that npx skills or a copy
by hand installed are replaced (inspan skills install --take-over) unless you say no. A rerun
brings skills inspan installed to the new release without asking. -Workflow and -NoWorkflow
answer for unattended runs; with no console to ask on, the answer is yes.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File install.ps1
powershell -ExecutionPolicy Bypass -File install.ps1 -Version v0.4.0
powershell -ExecutionPolicy Bypass -File install.ps1 -Archive inspan-0.4.0-x86_64-pc-windows-msvc.zip -Sums SHA256SUMS
powershell -ExecutionPolicy Bypass -File install.ps1 -NoWorkflow
powershell -ExecutionPolicy Bypass -File install.ps1 -Uninstall
#>
[CmdletBinding(DefaultParameterSetName = 'Release')]
param(
    [Parameter(ParameterSetName = 'Release')]
    [string]$Version,
    [Parameter(ParameterSetName = 'Archive', Mandatory = $true)]
    [string]$Archive,
    [Parameter(ParameterSetName = 'Archive', Mandatory = $true)]
    [string]$Sums,
    [Parameter(ParameterSetName = 'Uninstall', Mandatory = $true)]
    [switch]$Uninstall,
    [Parameter(ParameterSetName = 'Release')]
    [Parameter(ParameterSetName = 'Archive')]
    [switch]$Workflow,
    [Parameter(ParameterSetName = 'Release')]
    [Parameter(ParameterSetName = 'Archive')]
    [switch]$NoWorkflow,
    [switch]$FilesOnly
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Set-StrictMode -Version Latest

$Mode = $PSCmdlet.ParameterSetName
if ($Workflow -and $NoWorkflow) {
    throw 'install.ps1: -Workflow and -NoWorkflow cannot be combined'
}
$Repo = 'OttoOps/inspan'
$Releases = if ($env:INSPAN_RELEASES_URL) { $env:INSPAN_RELEASES_URL } elseif ($env:T3CM_RELEASES_URL) { $env:T3CM_RELEASES_URL } else { "https://github.com/$Repo/releases" }
$Target = 'x86_64-pc-windows-msvc'
$TaskName = 'inspan'
$LegacyTaskName = 't3-codemode'
$InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\inspan'
$Exe = Join-Path $InstallDir 'inspan.exe'
$ShimDir = Join-Path $env:LOCALAPPDATA 'Programs\t3-codemode'
$Shim = Join-Path $ShimDir 't3cm.exe'
$StoreDir = Join-Path $env:LOCALAPPDATA 'inspan'
$Log = Join-Path $StoreDir 'logs\inspan.log'
$McpName = 'inspan'
$LegacyMcpName = 't3cm'
$McpBin = $Exe
$McpAdd = @('mcp', 'add', '--transport', 'http', '--scope', 'user', $McpName, 'http://127.0.0.1:47731/mcp',
    '--header', 'X-T3-Thread: ${T3CODE_THREAD_ID}', '--header', 'X-T3-Config-Dir: ${CLAUDE_CONFIG_DIR:-}')
$T3Home = if ($env:T3CODE_HOME) { $env:T3CODE_HOME } else { Join-Path $env:USERPROFILE '.t3' }
$AntigravityDir = Join-Path $T3Home 'userdata\providers\antigravity'
$AntigravityCaveat = "Note: adding $McpName to Antigravity's mcp_config.json stops T3 Code from using Antigravity as its system text-generation model (for titles and similar tasks). Antigravity agent threads still work; select another system model in T3 Code if you use Antigravity there."

function Fail([string]$Message) {
    throw "install.ps1: $Message"
}

function Invoke-Native([string]$Command, [string[]]$Arguments) {
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $global:LASTEXITCODE = $null
    try {
        & $Command @Arguments *> $null
    } finally {
        $ErrorActionPreference = $saved
    }
    return $LASTEXITCODE
}

function Get-LatestTag {
    try {
        $response = Invoke-WebRequest -Uri "$Releases/latest" -Method Head -UseBasicParsing
    } catch {
        Fail "could not reach $Releases/latest: $($_.Exception.Message)"
    }
    $base = $response.BaseResponse
    $uri = if ($base.PSObject.Properties['ResponseUri']) { $base.ResponseUri } else { $base.RequestMessage.RequestUri }
    $tag = $uri.Segments[-1]
    if ($tag -notmatch '^v[0-9]') {
        Fail "no published release at $Releases yet"
    }
    return $tag
}

function Get-File([string]$Url, [string]$Path) {
    try {
        Invoke-WebRequest -Uri $Url -OutFile $Path -UseBasicParsing
    } catch {
        Fail "download failed: $Url ($($_.Exception.Message))"
    }
}

function Test-Checksum([string]$File, [string]$SumsFile) {
    $name = Split-Path $File -Leaf
    $want = $null
    foreach ($line in Get-Content -LiteralPath $SumsFile) {
        if ($line -match '^([0-9a-fA-F]{64}) [ *](.+)$' -and $Matches[2] -eq $name) {
            $want = $Matches[1].ToLowerInvariant()
            break
        }
    }
    if (-not $want) {
        Fail "$name is not listed in $SumsFile"
    }
    $got = (Get-FileHash -Algorithm SHA256 -LiteralPath $File).Hash.ToLowerInvariant()
    if ($got -ne $want) {
        Fail "checksum mismatch for ${name}: SHA256SUMS says $want, the file is $got"
    }
    Write-Host "Checksum OK: $name"
}

function Test-Provenance([string]$File) {
    if (-not (Get-Command gh -ErrorAction SilentlyContinue) -or (Invoke-Native gh @('auth', 'status')) -ne 0) {
        Write-Host 'gh is missing or not signed in; skipped the provenance check (gh attestation verify).'
        return
    }
    if ((Invoke-Native gh @('attestation', 'verify', $File, '-R', $Repo)) -ne 0) {
        Fail "gh attestation verify failed for $(Split-Path $File -Leaf)"
    }
    Write-Host "Provenance OK: $(Split-Path $File -Leaf) has a build attestation from $Repo"
}

function Stop-Inspan {
    foreach ($name in @($TaskName, $LegacyTaskName)) {
        if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
            Disable-ScheduledTask -TaskName $name | Out-Null
            Stop-ScheduledTask -TaskName $name
        }
    }
    for ($i = 0; $i -lt 50; $i++) {
        $running = @(Get-Process -Name inspan, t3cm -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe -or $_.Path -eq $Shim })
        if ($running.Count -eq 0) {
            return
        }
        if ($i -eq 25) {
            $running | Stop-Process -Force
        }
        Start-Sleep -Milliseconds 200
    }
    Fail "inspan is still running from $Exe or $Shim"
}

function Wait-Inspan {
    $want = (& $Exe --version) -replace '^inspan ', ''
    $port = '47731'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 45) {
        try {
            $health = Invoke-RestMethod -Uri "http://127.0.0.1:$port/healthz" -TimeoutSec 2 -UseBasicParsing
            if ($health.version -eq $want) {
                return
            }
        } catch {
            $health = $null
        }
        Start-Sleep -Seconds 1
    }
    Fail "the $TaskName task did not answer as inspan $want on 127.0.0.1:$port within 45 seconds"
}

function Remove-LegacyTask {
    if (Get-ScheduledTask -TaskName $LegacyTaskName -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $LegacyTaskName -Confirm:$false
        Write-Host "Removed the $LegacyTaskName task; the $TaskName task replaces it."
    }
}

function Register-Inspan {
    $user = "$env:USERDOMAIN\$env:USERNAME"
    $action = New-ScheduledTaskAction -Execute $Exe -Argument "serve --log-file `"$Log`"" -WorkingDirectory $InstallDir
    $atLogon = New-ScheduledTaskTrigger -AtLogOn -User $user
    $every5Minutes = New-ScheduledTaskTrigger -Once -At (Get-Date) -RepetitionInterval (New-TimeSpan -Minutes 5)
    $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
        -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew `
        -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
    Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger @($atLogon, $every5Minutes) -Principal $principal -Settings $settings `
        -Description 'inspan: Code Mode MCP server for T3 Code (inspan serve)' -Force | Out-Null
}

function Write-Utf8NoBom([string]$Path, [string]$Content) {
    $tmp = "$Path.t3cm-tmp"
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    try {
        [IO.File]::WriteAllText($tmp, $Content, $utf8NoBom)
        Move-Item -LiteralPath $tmp -Destination $Path -Force
    } catch {
        Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
        throw
    }
}

function New-JsonDict {
    return (New-Object 'System.Collections.Generic.Dictionary[string, object]')
}

function ConvertFrom-CaseSensitiveJsonObject([string]$Raw) {
    $text = $Raw
    if ($text.Length -gt 0 -and $text[0] -eq [char]0xFEFF) {
        $text = $text.Substring(1)
    }
    if ([string]::IsNullOrWhiteSpace($text)) {
        return (New-JsonDict)
    }
    if ($PSVersionTable.PSVersion.Major -lt 6) {
        Add-Type -AssemblyName System.Web.Extensions
        $ser = New-Object System.Web.Script.Serialization.JavaScriptSerializer
        $ser.MaxJsonLength = [int]::MaxValue
        $parsed = $ser.DeserializeObject($text)
        if (-not (Test-JsonDict $parsed)) {
            throw 'top level must be a JSON object'
        }
        return $parsed
    }
    $jdoc = [System.Text.Json.JsonDocument]::Parse($text)
    try {
        if ($jdoc.RootElement.ValueKind -ne [System.Text.Json.JsonValueKind]::Object) {
            throw 'top level must be a JSON object'
        }
        function Convert-JsonElement([System.Text.Json.JsonElement]$El) {
            switch ($El.ValueKind) {
                'Object' {
                    $d = New-JsonDict
                    foreach ($p in $El.EnumerateObject()) {
                        $d[$p.Name] = Convert-JsonElement $p.Value
                    }
                    return $d
                }
                'Array' {
                    $list = New-Object System.Collections.ArrayList
                    foreach ($item in $El.EnumerateArray()) {
                        [void]$list.Add((Convert-JsonElement $item))
                    }
                    return ,($list.ToArray())
                }
                'String' { return $El.GetString() }
                'Number' {
                    $l = [int64]0
                    if ($El.TryGetInt64([ref]$l)) { return $l }
                    return $El.GetDouble()
                }
                'True' { return $true }
                'False' { return $false }
                default { return $null }
            }
        }
        return (Convert-JsonElement $jdoc.RootElement)
    } finally {
        $jdoc.Dispose()
    }
}

function Get-JsonDepth([object]$Node, [int]$Current) {
    if ($Current -gt 100) {
        return $Current
    }
    $max = $Current
    if (Test-JsonDict $Node) {
        foreach ($v in $Node.Values) {
            $d = Get-JsonDepth $v ($Current + 1)
            if ($d -gt $max) { $max = $d }
            if ($max -gt 100) { return $max }
        }
    } elseif ($Node -is [System.Array]) {
        foreach ($v in $Node) {
            $d = Get-JsonDepth $v ($Current + 1)
            if ($d -gt $max) { $max = $d }
            if ($max -gt 100) { return $max }
        }
    }
    return $max
}

function ConvertTo-LosslessJson([object]$Doc) {
    if ((Get-JsonDepth $Doc 0) -gt 99) {
        throw 'JSON nesting depth exceeds 99 levels'
    }
    return (($Doc | ConvertTo-Json -Depth 100) + "`n")
}

function Test-JsonDict([object]$Obj) {
    return ($null -ne $Obj -and $Obj -is [System.Collections.Generic.IDictionary[string, object]])
}

function Test-OurStdioEntry([object]$Entry) {
    if (-not (Test-JsonDict $Entry)) {
        return $false
    }
    if (-not $Entry.ContainsKey('command') -or -not $Entry.ContainsKey('args')) {
        return $false
    }
    $cmd = $Entry['command']
    $argsVal = $Entry['args']
    if ($cmd -isnot [string] -or $argsVal -isnot [System.Array] -or $argsVal.Count -lt 1 -or $argsVal[0] -cne 'stdio') {
        return $false
    }
    $base = ($cmd -replace '\\', '/').Split('/')[-1]
    return ($base -ceq $McpName -or $base -ieq "$McpName.exe" -or $base -ceq $LegacyMcpName -or $base -ieq "$LegacyMcpName.exe")
}

function Test-AntigravityHelper {
    return ((Test-Path -LiteralPath $Exe -PathType Leaf) -and (Invoke-Native $Exe @('antigravity-mcp', '--help')) -eq 0)
}

function Get-AntigravityConfigs {
    if (-not (Test-Path -LiteralPath $AntigravityDir -PathType Container)) {
        return @()
    }
    $configs = @()
    foreach ($profile in @(Get-ChildItem -LiteralPath $AntigravityDir -Directory -ErrorAction SilentlyContinue | Sort-Object Name)) {
        $configDir = Join-Path $profile.FullName 'config'
        if (Test-Path -LiteralPath $configDir -PathType Container) {
            $configs += Join-Path $configDir 'mcp_config.json'
        }
    }
    return $configs
}

function Register-AntigravityMcp {
    if (-not (Test-Path -LiteralPath $AntigravityDir -PathType Container)) {
        return
    }
    if (Test-AntigravityHelper) {
        & $Exe antigravity-mcp --bin $McpBin | Out-Host
        return
    }
    $wrote = $false
    foreach ($cfg in @(Get-AntigravityConfigs)) {
        try {
            if (Test-Path -LiteralPath $cfg -PathType Container) {
                Write-Warning "could not update Antigravity MCP config at $cfg (path is a directory); left as is."
                continue
            }
            $doc = $null
            if (Test-Path -LiteralPath $cfg -PathType Leaf) {
                $raw = [IO.File]::ReadAllText($cfg)
                $doc = ConvertFrom-CaseSensitiveJsonObject $raw
            } else {
                $doc = New-JsonDict
            }
            if (-not (Test-JsonDict $doc)) {
                Write-Warning "could not update Antigravity MCP config at $cfg (top level must be a JSON object); left as is."
                continue
            }
            if (-not $doc.ContainsKey('mcpServers')) {
                $doc['mcpServers'] = New-JsonDict
            } elseif (-not (Test-JsonDict $doc['mcpServers'])) {
                Write-Warning "could not update Antigravity MCP config at $cfg (mcpServers is not a JSON object); left as is."
                continue
            }
            $servers = $doc['mcpServers']
            $changed = $false
            if ($LegacyMcpName -cne $McpName -and $servers.ContainsKey($LegacyMcpName) -and (Test-OurStdioEntry $servers[$LegacyMcpName])) {
                if (-not $servers.ContainsKey($McpName)) {
                    $servers[$McpName] = $servers[$LegacyMcpName]
                }
                [void]$servers.Remove($LegacyMcpName)
                $changed = $true
            }
            if ($servers.ContainsKey($McpName)) {
                $existing = $servers[$McpName]
                if (-not (Test-OurStdioEntry $existing)) {
                    Write-Host "Antigravity already has an incompatible MCP server named $McpName in $cfg; left as is."
                    continue
                }
                if (-not $existing.ContainsKey('tools')) {
                    $existing['tools'] = New-JsonDict
                } elseif (-not (Test-JsonDict $existing['tools'])) {
                    Write-Warning "could not update Antigravity MCP config at $cfg (mcpServers.$McpName.tools is not a JSON object); left as is."
                    continue
                }
                $tools = $existing['tools']
                $badTool = $false
                foreach ($toolName in @('search', 'execute')) {
                    if (-not $tools.ContainsKey($toolName)) {
                        $tcfg = New-JsonDict
                        $tcfg['eager'] = $true
                        $tools[$toolName] = $tcfg
                        $changed = $true
                    } elseif (-not (Test-JsonDict $tools[$toolName])) {
                        Write-Warning "could not update Antigravity MCP config at $cfg (mcpServers.$McpName.tools.$toolName is not a JSON object); left as is."
                        $badTool = $true
                        break
                    } elseif (-not $tools[$toolName].ContainsKey('eager') -or $tools[$toolName]['eager'] -isnot [bool] -or -not $tools[$toolName]['eager']) {
                        $tools[$toolName]['eager'] = $true
                        $changed = $true
                    }
                }
                if ($badTool -or -not $changed) {
                    continue
                }
            } else {
                $searchCfg = New-JsonDict
                $searchCfg['eager'] = $true
                $execCfg = New-JsonDict
                $execCfg['eager'] = $true
                $toolsCfg = New-JsonDict
                $toolsCfg['search'] = $searchCfg
                $toolsCfg['execute'] = $execCfg
                $entry = New-JsonDict
                $entry['command'] = $McpBin
                $entry['args'] = [object[]]@('stdio')
                $entry['tools'] = $toolsCfg
                $servers[$McpName] = $entry
                $changed = $true
            }
            if ($changed) {
                Write-Utf8NoBom $cfg (ConvertTo-LosslessJson $doc)
                Write-Host "Registered $McpName for Antigravity in $cfg"
                $wrote = $true
            }
        } catch {
            Write-Warning "could not update Antigravity MCP config at ${cfg}: $($_.Exception.Message); left as is."
        }
    }
    if ($wrote) {
        Write-Host $AntigravityCaveat
    }
}

function Unregister-AntigravityMcp {
    if (-not (Test-Path -LiteralPath $AntigravityDir -PathType Container)) {
        return $true
    }
    if (Test-AntigravityHelper) {
        & $Exe antigravity-mcp --remove | Out-Host
        return ($LASTEXITCODE -eq 0)
    }
    $ok = $true
    foreach ($cfg in @(Get-AntigravityConfigs)) {
        if (-not (Test-Path -LiteralPath $cfg -PathType Leaf)) {
            continue
        }
        $owned = $false
        try {
            $raw = [IO.File]::ReadAllText($cfg)
            if ([string]::IsNullOrWhiteSpace($raw)) {
                continue
            }
            $doc = ConvertFrom-CaseSensitiveJsonObject $raw
            if (-not $doc.ContainsKey('mcpServers') -or -not (Test-JsonDict $doc['mcpServers'])) {
                continue
            }
            $servers = $doc['mcpServers']
            $names = @(@($McpName, $LegacyMcpName) | Where-Object { $servers.ContainsKey($_) -and (Test-OurStdioEntry $servers[$_]) })
            if ($names.Count -eq 0) {
                continue
            }
            $owned = $true
            foreach ($name in $names) {
                [void]$servers.Remove($name)
            }
            Write-Utf8NoBom $cfg (ConvertTo-LosslessJson $doc)
            Write-Host "Removed $McpName for Antigravity from $cfg"
        } catch {
            Write-Warning "could not update Antigravity MCP config at ${cfg}: $($_.Exception.Message); left as is."
            if ($owned) {
                $ok = $false
            }
        }
    }
    return $ok
}

function Register-Mcp {
    if ((Invoke-Native $Exe @('mcp-update', '--help')) -eq 0) {
        & $Exe mcp-update | Out-Host
        if ($LASTEXITCODE -ne 0) {
            Fail 'inspan mcp-update failed'
        }
    } else {
        $script:McpName = $LegacyMcpName
        $script:McpAdd[6] = $LegacyMcpName
        $script:McpBin = $Shim
    }
    if (-not (Get-Command claude -ErrorAction SilentlyContinue)) {
        Write-Host 'claude is not on PATH; register the MCP server yourself:'
        Write-Host "  claude $(($McpAdd | ForEach-Object { if ($_ -match ' ') { "'$_'" } else { $_ } }) -join ' ')"
    } elseif ((Invoke-Native claude @('mcp', 'get', $McpName)) -eq 0) {
        Write-Host "Claude Code already has an MCP server named $McpName; left as is."
    } else {
        & claude @McpAdd
        if ($LASTEXITCODE -ne 0) {
            Fail 'claude mcp add failed'
        }
    }
    Register-AntigravityMcp
}

function Connect-GithubApp {
    if ((Invoke-Native $Exe @('github-app', 'setup', '--help')) -eq 0) {
        & $Exe github-app setup --if-configured | Out-Host
        if ($LASTEXITCODE -ne 0) {
            Write-Warning "Agents' gh and git still use your own GitHub login; fix what inspan printed, then run: & '$Exe' github-app setup"
        }
    }
}

function Disconnect-GithubApp {
    if ((Test-Path -LiteralPath $Exe) -and (Invoke-Native $Exe @('github-app', 'setup', '--help')) -eq 0) {
        & $Exe github-app setup --remove | Out-Host
        if ($LASTEXITCODE -ne 0) {
            Write-Warning "Could not undo the GitHub App wiring; run: & '$Exe' github-app setup --remove"
        }
    }
}

function Get-SkillsState {
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $json = (& $Exe skills status --json 2> $null) -join "`n"
    } finally {
        $ErrorActionPreference = $saved
    }
    try {
        return $json | ConvertFrom-Json
    } catch {
        return $null
    }
}

function Test-CanAsk {
    if (-not [Environment]::UserInteractive -or [Console]::IsInputRedirected) {
        return $false
    }
    return -not ([Environment]::GetCommandLineArgs() | Where-Object { $_ -match '^-noni' })
}

function Confirm-Yes([string]$Question) {
    if (-not (Test-CanAsk)) {
        Write-Host "$Question Yes: there is no console to ask on (-NoWorkflow says no)."
        return $true
    }
    try {
        $answer = Read-Host "$Question [Y/n]"
    } catch {
        $answer = ''
    }
    return $answer -notmatch '^\s*n'
}

function Install-Workflow {
    $state = Get-SkillsState
    if ($state -and $state.installed) {
        $cmd = @('update')
    } elseif ($state -and $state.foreign) {
        $cmd = @('install', '--take-over')
        $question = "npx skills or a copy by hand installed the Inspan workflow skills here. Replace them with this release's, and have inspan keep them current?"
    } else {
        $cmd = @('install')
        $question = 'Use the Inspan workflow?'
    }
    $leave = "Left the Inspan workflow skills alone; to have inspan manage them, run: & '$Exe' skills $($cmd -join ' ')"
    if ($NoWorkflow) {
        Write-Host $leave
        return $true
    }
    if (-not $Workflow) {
        if ($cmd[0] -eq 'update') {
            Write-Host 'inspan installed the Inspan workflow skills here, so this install brings them to its release (-NoWorkflow skips that).'
        } elseif (-not (Confirm-Yes $question)) {
            Write-Host $leave
            return $true
        }
    }
    & $Exe skills @cmd | Out-Host
    return $LASTEXITCODE -eq 0
}

function Install-Inspan {
    $work = Join-Path ([IO.Path]::GetTempPath()) ("inspan-install-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        if ($Mode -eq 'Archive') {
            $zip = (Resolve-Path -LiteralPath $Archive).Path
            $sumsFile = (Resolve-Path -LiteralPath $Sums).Path
        } else {
            if ($Releases -notmatch '^(https://|http://(127\.0\.0\.1|localhost)(:[0-9]+)?(/|$))') {
                Fail "INSPAN_RELEASES_URL must be https (plain http only on 127.0.0.1 or localhost): $Releases"
            }
            $tag = if ($Version) { $Version } else { Get-LatestTag }
            if (-not $tag.StartsWith('v')) {
                $tag = "v$tag"
            }
            $name = "inspan-$($tag.Substring(1))-$Target.zip"
            $zip = Join-Path $work $name
            $sumsFile = Join-Path $work 'SHA256SUMS'
            Get-File "$Releases/download/$tag/$name" $zip
            Get-File "$Releases/download/$tag/SHA256SUMS" $sumsFile
        }
        Test-Checksum $zip $sumsFile
        if ($Mode -eq 'Archive') {
            Write-Host "Local archive: provenance not checked; run gh attestation verify $zip -R $Repo for a release download."
        } else {
            Test-Provenance $zip
        }
        $name = Split-Path $zip -Leaf
        if ($name -notmatch '^inspan-.+\.zip$') {
            Fail "$name is not an inspan Windows release archive (inspan-<version>-$Target.zip)"
        }
        Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $work 'x')
        $new = Join-Path $work "x\$($name -replace '\.zip$', '')\inspan.exe"
        if (-not (Test-Path -LiteralPath $new)) {
            Fail "$name has no inspan.exe in its top-level folder"
        }
        if ((Invoke-Native $new @('--version')) -ne 0) {
            Fail "the inspan.exe in $name does not run on this machine"
        }

        New-Item -ItemType Directory -Force -Path $InstallDir, $ShimDir, (Split-Path $Log) | Out-Null
        Copy-Item -LiteralPath $new -Destination "$Exe.new" -Force
        Copy-Item -LiteralPath $new -Destination "$Shim.new" -Force
        $wasEnabled = @()
        $migrating = (-not $FilesOnly) -and [bool](Get-ScheduledTask -TaskName $LegacyTaskName -ErrorAction SilentlyContinue)
        $hadTask = [bool](Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue)
        $kept = @{}
        $replaced = @()
        if (-not $FilesOnly) {
            foreach ($taskName in @($TaskName, $LegacyTaskName)) {
                $existing = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
                if ($existing -and $existing.State -ne 'Disabled') {
                    $wasEnabled += $taskName
                }
            }
        }
        try {
            if (-not $FilesOnly) {
                Stop-Inspan
            }
            if ($migrating) {
                foreach ($path in @($Exe, $Shim)) {
                    if (Test-Path -LiteralPath $path -PathType Leaf) {
                        $copy = Join-Path $work ("keep-" + (Split-Path $path -Leaf))
                        Copy-Item -LiteralPath $path -Destination $copy -Force
                        $kept[$path] = $copy
                    }
                }
            }
            Move-Item -LiteralPath "$Exe.new" -Destination $Exe -Force
            $replaced += $Exe
            Move-Item -LiteralPath "$Shim.new" -Destination $Shim -Force
            $replaced += $Shim
            if ($FilesOnly) {
                Write-Host "Installed $Exe and $Shim; no logon task registered (-FilesOnly)."
                if (Get-ScheduledTask -TaskName $LegacyTaskName -ErrorAction SilentlyContinue) {
                    Write-Host "The old $LegacyTaskName task is still registered; remove it with: Unregister-ScheduledTask -TaskName $LegacyTaskName -Confirm:`$false"
                }
            } else {
                Register-Inspan
                Start-ScheduledTask -TaskName $TaskName
                if ($migrating) {
                    Wait-Inspan
                }
                Remove-LegacyTask
            }
        } catch {
            if ($migrating) {
                Stop-Inspan
                if (-not $hadTask -and (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue)) {
                    Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
                }
                foreach ($path in $replaced) {
                    if ($kept.ContainsKey($path)) {
                        Copy-Item -LiteralPath $kept[$path] -Destination $path -Force
                    } else {
                        Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
                    }
                }
                Write-Warning "Put the old $LegacyTaskName task and t3cm.exe back."
            }
            foreach ($taskName in $wasEnabled) {
                if (Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue) {
                    Enable-ScheduledTask -TaskName $taskName | Out-Null
                    Start-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
                }
            }
            throw
        }
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    $skillsOk = Install-Workflow
    Register-Mcp
    Connect-GithubApp
    $installed = (& $Exe --version) -replace '^inspan ', ''
    Write-Host "inspan $installed installed. Check it with: & '$Exe' status   Logs: $Log"
    Write-Host "For one release, $Shim runs inspan with a notice; switch your scripts to inspan."
    if (-not $skillsOk) {
        Fail "inspan is installed, but its workflow skills are not; fix what inspan skills install printed, then run: & '$Exe' skills install"
    }
}

function Uninstall-Inspan {
    if (-not $FilesOnly) {
        Stop-Inspan
        foreach ($name in @($TaskName, $LegacyTaskName)) {
            if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
                Unregister-ScheduledTask -TaskName $name -Confirm:$false
            }
        }
    }
    Disconnect-GithubApp
    if ((Test-Path -LiteralPath $Exe -PathType Leaf) -and (Invoke-Native $Exe @('codex-mcp-remove', '--help')) -eq 0) {
        & $Exe codex-mcp-remove | Out-Host
        if ($LASTEXITCODE -ne 0) {
            Fail 'Codex MCP cleanup failed. Fix the config and retry -Uninstall.'
        }
    }
    $agyOk = Unregister-AntigravityMcp
    if ($agyOk) {
        foreach ($dir in @($InstallDir, $ShimDir)) {
            if (Test-Path -LiteralPath $dir) {
                try {
                    Remove-Item -LiteralPath $dir -Recurse -Force
                } catch {
                    Fail "could not remove ${dir}: $($_.Exception.Message). Stop inspan.exe and t3cm.exe and run -Uninstall again."
                }
            }
        }
    } else {
        Write-Warning "Kept $Exe because Antigravity MCP cleanup failed; fix permissions and run -Uninstall again."
    }
    if (Get-Command claude -ErrorAction SilentlyContinue) {
        foreach ($name in @($McpName, $LegacyMcpName)) {
            if ((Invoke-Native claude @('mcp', 'get', $name)) -eq 0 -and
                (Invoke-Native claude @('mcp', 'remove', '--scope', 'user', $name)) -ne 0) {
                Write-Warning "could not remove the $name MCP entry; retry with: claude mcp remove --scope user $name"
            }
        }
    } else {
        Write-Host "claude is not on PATH; remove the MCP entry with: claude mcp remove --scope user $McpName"
    }
    if (-not $agyOk) {
        Fail 'Antigravity MCP cleanup did not complete; fix permissions and run -Uninstall again.'
    }
    Write-Host "inspan removed. Its store and logs stay in $StoreDir, and an older release's in $(Join-Path $env:LOCALAPPDATA 't3-codemode'); delete them to drop memory and links."
}

if ($Uninstall) {
    Uninstall-Inspan
} else {
    Install-Inspan
}
