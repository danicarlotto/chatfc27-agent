function Invoke-ChatFC27Codec {
    param([string]$Codec, [string]$Command, [string]$Save,
        [string]$Team, [string]$Career, [string]$CareerTeam, [string]$ExtraArguments = '')
    $process = [Diagnostics.Process]::new()
    try {
        $process.StartInfo.FileName = $Codec
        $process.StartInfo.Arguments = $Command + ' "' + $Save + '"'
        if ($Command -eq 'snapshot' -and $Team) { $process.StartInfo.Arguments += ' ' + $Team }
        if ($ExtraArguments) { $process.StartInfo.Arguments += ' ' + $ExtraArguments }
        $process.StartInfo.CreateNoWindow = $true
        $process.StartInfo.UseShellExecute = $false
        $process.StartInfo.RedirectStandardOutput = $true
        $process.StartInfo.RedirectStandardError = $true
        $process.StartInfo.StandardOutputEncoding = [Text.Encoding]::UTF8
        $process.StartInfo.StandardErrorEncoding = [Text.Encoding]::UTF8
        [void]$process.StartInfo.EnvironmentVariables.Remove('CHATFC27_CAREER_ID')
        [void]$process.StartInfo.EnvironmentVariables.Remove('CHATFC27_CAREER_CLUB')
        if ($Career) {
            $process.StartInfo.EnvironmentVariables['CHATFC27_CAREER_ID'] = $Career
            $process.StartInfo.EnvironmentVariables['CHATFC27_CAREER_CLUB'] = $CareerTeam
        }
        [void]$process.Start()
        $output = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        if (!$process.WaitForExit(25000)) {
            $process.Kill()
            throw 'A leitura do save demorou demais.'
        }
        if ($process.ExitCode -ne 0) { throw ('Falha ao ler o save. ' + $stderr.GetAwaiter().GetResult().Trim()) }
        return $output.GetAwaiter().GetResult()
    } finally { $process.Dispose() }
}

function Set-ChatFC27SavedOverall {
    param([string]$Codec, [IO.FileInfo]$File, [object]$Base, [object]$Change)
    if ($Change.revision -cne $Base.revision -or
        !(Test-ChatFC27Integer $Change.player_id 1 524287) -or
        !(Test-ChatFC27OverallTarget $Change)) { return $false }
    $players = @($Base.players | Where-Object { $_.id -eq $Change.player_id })
    if ($players.Count -ne 1 -or $players[0].rating -ne $Change.current) { return $false }

    $mutex = [Threading.Mutex]::new($false,'Local\ChatFC27.OverallSave')
    $locked = $false
    $suffix = [guid]::NewGuid().ToString('N')
    $staged = Join-Path $File.DirectoryName ('.chatfc27-overall-' + $suffix + '.tmp')
    try {
        try { $locked = $mutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $locked = $true }
        if (!$locked -or (Get-Process -Name FC27 -ErrorAction SilentlyContinue)) { return $false }
        $arguments = '"{0}" {1} {2} {3} {4} {5}' -f $staged, $Base.club.id, $Change.player_id,
            $Change.current, $Change.target, $Base.revision
        $report = Invoke-ChatFC27Codec $Codec 'copy-overall' $File.FullName '' '' '' $arguments | ConvertFrom-Json
        if ($report.revision -cnotmatch '^[a-f0-9]{64}$' -or
            (Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash -ine $report.revision) {
            throw 'A cópia com o novo OVR não pôde ser verificada.'
        }
        if ((Get-FileHash -LiteralPath $File.FullName -Algorithm SHA256).Hash -ine $Base.revision -or
            (Get-Process -Name FC27 -ErrorAction SilentlyContinue)) { return $false }
        $backup = Join-Path $File.DirectoryName ('.chatfc27-before-overall-' + $suffix + '.bak')
        [IO.File]::Replace($staged, $File.FullName, $backup)
        return $true
    } finally {
        if ([IO.File]::Exists($staged)) { [IO.File]::Delete($staged) }
        if ($locked) { $mutex.ReleaseMutex() }
        $mutex.Dispose()
    }
}

function Resolve-ChatFC27InboxText($Message, $Catalog) {
    foreach ($language in @('portuguese', 'english')) {
        $table = $Catalog.$language
        $entry = if ($table) { $table.PSObject.Properties[$Message.key] }
        if (!$entry -or $entry.Name -cne $Message.key -or $entry.Value -isnot [string]) { continue }
        $template = $entry.Value
        $arguments = $Message.arguments
        $valid = $true
        foreach ($placeholder in [regex]::Matches($template, '%([1-8])s')) {
            $index = [int]$placeholder.Groups[1].Value - 1
            if ($null -eq $arguments -or $index -ge @($arguments).Count -or $arguments[$index] -isnot [string]) {
                $valid = $false
                break
            }
        }
        if (!$valid) { continue }
        $body = [regex]::Replace($template, '%([1-8])s', [Text.RegularExpressions.MatchEvaluator]{
            param($placeholder)
            $value = $arguments[[int]$placeholder.Groups[1].Value - 1]
            if ($language -ne 'english' -and $value -ceq 'Boss') { return 'Chefe' }
            if ($value -ceq '@position:CB' -and $Message.key -cin @(
                'CM_Chat_SquadReplacement_Message_2', 'CM_Chat_SquadReplacement_Message_2_MgrF')) {
                if ($language -eq 'english') { return 'centre back' }
                return 'zagueiro'
            }
            return $value
        }).Trim()
        if (!$body -or $body -match '%[0-9A-Za-z]|\{[0-9]' -or [Text.Encoding]::UTF8.GetByteCount($body) -gt 480) { continue }
        $source = if ($language -eq 'portuguese') { 'game_text_pt' } else { 'game_text_en' }
        return [pscustomobject]@{Text=$body;Source=$source}
    }
}

function Get-ChatFC27WindowsDevice([Uri]$Site) {
    $values = @{}
    try {
        $guid = (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Cryptography' -Name MachineGuid -ErrorAction Stop).MachineGuid
        $parsed = [Guid]::Empty
        if ([Guid]::TryParse($guid, [ref]$parsed) -and $parsed -ne [Guid]::Empty) {
            $values.windows = $parsed.ToString('D')
        }
    } catch {}
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $fingerprints = @{}
        foreach ($kind in $values.Keys) {
            $inputText = 'ChatFC27/device/v1|' + $Site.IdnHost + '|' + $kind + '|' + $values[$kind]
            $bytes = [Text.Encoding]::UTF8.GetBytes($inputText)
            $fingerprints[$kind] = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '').ToLowerInvariant()
        }
        return $fingerprints
    } finally { $sha.Dispose() }
}

function Connect-ChatFC27WindowsDevice($Http, [Uri]$Site) {
    if ($Site.Scheme -ne 'https') { return }
    $key = $Site.AbsoluteUri
    if (!$script:chatfc27DeviceCache) { $script:chatfc27DeviceCache = @{} }
    if (!$script:chatfc27DeviceCache.ContainsKey($key)) {
        $script:chatfc27DeviceCache[$key] = Get-ChatFC27WindowsDevice $Site
    }
    $device = ConvertTo-Json -InputObject $script:chatfc27DeviceCache[$key] -Compress
    $json = '{"device":' + $device + '}'
    $content = [Net.Http.StringContent]::new($json, [Text.Encoding]::UTF8, 'application/json')
    try {
        $response = $Http.PostAsync([Uri]::new($Site,'api.php?action=agent_pair'), $content).GetAwaiter().GetResult()
        try {
            if ([int]$response.StatusCode -eq 404) { return }
            if (!$response.IsSuccessStatusCode) {
                $failure = $null
                try { $failure = ConvertFrom-Json ($response.Content.ReadAsStringAsync().GetAwaiter().GetResult()) } catch {}
                switch ($failure.error) {
                    'device_trial_used' { throw 'Este Windows já usa o plano grátis em outra conta. Entre no ChatFC27 com essa conta.' }
                    'device_required' { throw 'Não foi possível identificar este Windows. Confira se a instalação consegue ler os dados do sistema.' }
                    'device_token_in_use' { throw 'Este token já está vinculado a outro computador. Gere um token na sua conta.' }
                    'subscription_required' { throw 'O acesso desta conta expirou. Consulte a assinatura no ChatFC27.' }
                    'unauthorized' { throw 'Token inválido, expirado ou revogado. Gere um novo token na sua conta.' }
                    default {
                        $status = [int]$response.StatusCode
                        throw "O ChatFC27 não confirmou a conexão (HTTP $status). Tente novamente ou use Conectar meu PC no site."
                    }
                }
            }
            $header = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($device))
            $Http.DefaultRequestHeaders.Add('X-ChatFC27-Device', $header)
        } finally { $response.Dispose() }
    } finally { $content.Dispose() }
}

# Choices made in the setup wizard. Installs configured before 2.0.0 keep the previous behaviour.
function Get-ChatFC27Consent {
    $settings = $null
    try {
        $path = Join-Path $env:LOCALAPPDATA 'ChatFC27/settings.json'
        $settings = Get-Content -Raw -LiteralPath $path -ErrorAction Stop | ConvertFrom-Json
    } catch {}
    $value = { param($name) if (!$settings -or $null -eq $settings.$name) { $true } else { [bool]$settings.$name } }
    return [pscustomobject]@{ ApplyChanges = (& $value 'applyChanges'); LiveEditor = (& $value 'liveEditorScript') }
}

function Invoke-ChatFC27Sync {
    param($Codec, $Site, $Save, $Team, $Token, $Cache, $Career, $CareerTeam,
        [string]$ModuleDirectory, [bool]$SaveOnly = $false, [string]$SaveUid = '')
    $ErrorActionPreference = 'Stop'
    Add-Type -AssemblyName System.Net.Http
    . (Join-Path $ModuleDirectory 'LiveSync.ps1')
    . (Join-Path $ModuleDirectory 'Diagnostics.ps1')
    $siteUri = [Uri]::new($Site.TrimEnd('/') + '/', [UriKind]::Absolute)
    if (($siteUri.Scheme -ne 'https' -and !($siteUri.Scheme -eq 'http' -and $siteUri.IsLoopback)) -or
        $siteUri.UserInfo -or $siteUri.Query -or $siteUri.Fragment) { throw 'Informe a URL HTTPS do ChatFC27.' }
    if ($Token -cnotmatch '^[a-f0-9]{64}$') { throw 'Informe o token de sincronização.' }
    $diagnosticQueue = Get-ChatFC27DiagnosticQueue $siteUri $Token
    $agentVersion = Get-ChatFC27AgentVersion $ModuleDirectory
    $handler = [Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect = $false
    $http = [Net.Http.HttpClient]::new($handler)
    $request = $null
    $overall = $null
    $liveOveralls = @()
    $liveMorale = @()
    $diagnosticStage = 'setup'
    $originalDiagnostic = $null
    try {
        $http.Timeout = [TimeSpan]::FromSeconds(12)
        $http.DefaultRequestHeaders.Authorization = [Net.Http.Headers.AuthenticationHeaderValue]::new('Bearer',$Token)
        if ($Team -and $Team -notmatch '^[1-9][0-9]{0,9}$') { throw 'O ID do clube deve ser um número inteiro positivo.' }
        if (($Career -or $CareerTeam) -and
            ($Career -cnotmatch '^[a-f0-9]{64}$' -or $CareerTeam -notmatch '^[1-9][0-9]{0,9}$')) {
            throw 'A identidade da carreira está incompleta.'
        }
        $consent = Get-ChatFC27Consent
        if (!$consent.LiveEditor) { [void](Remove-ChatFC27LiveAutorun) }
        elseif (!$SaveOnly) { [void](Sync-ChatFC27LiveAutorun -ModuleDirectory $ModuleDirectory) }
        $diagnosticStage = 'pair'
        Connect-ChatFC27WindowsDevice $http $siteUri
        Send-ChatFC27Diagnostics $http $siteUri $diagnosticQueue
        $diagnosticStage = 'poll'
        $firedInGame = $false
        if ($Career) {
            $query = 'api.php?action=agent_pending&career=' + [Uri]::EscapeDataString($Career)
            $pendingResponse = $http.GetAsync([Uri]::new($siteUri,$query)).GetAwaiter().GetResult()
            try {
                if ($pendingResponse.StatusCode -ne [Net.HttpStatusCode]::NotFound) {
                    if (!$pendingResponse.IsSuccessStatusCode) { throw 'Não foi possível consultar pedidos de sincronização.' }
                    $pending = ConvertFrom-Json -InputObject ($pendingResponse.Content.ReadAsStringAsync().GetAwaiter().GetResult())
                    $overall = $pending.overall
                    $liveOveralls = $pending.live_overalls
                    $liveMorale = $pending.live_morale
                    if ($pending.fire_manager -and !$SaveOnly -and $consent.ApplyChanges) {
                        $fireMarker = $Save + '.fired'
                        if (!(Test-Path -LiteralPath $fireMarker)) {
                            try {
                                & $Codec fire-manager $Save
                                [IO.File]::WriteAllText($fireMarker, (Get-Date).ToString('o'))
                                $firedInGame = $true
                            } catch {}
                        } else {
                            $firedInGame = $true
                        }
                    }
                    if ($pending.request) {
                        if ($pending.request.id -cnotmatch '^[a-f0-9]{32}$' -or $pending.request.status -ne 'pending') {
                            throw 'O servidor retornou um pedido de sincronização inválido.'
                        }
                        $request = $pending.request
                    }
                }
            } finally { $pendingResponse.Dispose() }
        }
        try {
            $diagnosticStage = 'save'
            $liveRoot = Join-Path $env:LOCALAPPDATA 'ChatFC27/live'
            $captureLive = $request -and !$SaveOnly -and (Test-Path -LiteralPath (Join-Path $liveRoot 'hotkey.json'))
            $file = Get-Item -LiteralPath $Save -ErrorAction SilentlyContinue
            if ($file -isnot [IO.FileInfo]) { $file = $null }
            $dir = Split-Path -Parent $Save
            $reader = Get-Item -LiteralPath $Codec -ErrorAction SilentlyContinue
            $readerStamp = if ($reader) { ':' + $reader.LastWriteTimeUtc.Ticks + ':' + $reader.Length } else { '' }
            $catalogPath = Join-Path $env:LOCALAPPDATA 'ChatFC27/inbox-game-strings.json'
            $gameCatalogAsset = Get-Item -LiteralPath $catalogPath -ErrorAction SilentlyContinue
            $catalogStamp = if ($gameCatalogAsset) {
                ':' + $gameCatalogAsset.LastWriteTimeUtc.Ticks + ':' + $gameCatalogAsset.Length
            } else { '' }
            $scanStamp = $null
            if ($SaveUid -cmatch '^[a-f0-9]{31}$' -and $dir -and (Test-Path -LiteralPath $dir -PathType Container)) {
                $candidates = @(Get-ChildItem -LiteralPath $dir -Filter 'CmMgr*' -File |
                    Where-Object {
                        $_.Name -match '^CmMgr[A-Za-z0-9]+$' -and
                        (!$file -or $_.LastWriteTimeUtc -gt $file.LastWriteTimeUtc)
                    } | Sort-Object LastWriteTimeUtc -Descending)
                $scanStamp = $SaveUid + $readerStamp + ':' + (($candidates | ForEach-Object {
                    $_.FullName + ':' + $_.LastWriteTimeUtc.Ticks + ':' + $_.Length
                }) -join '|')
                if (!$file -or $scanStamp -cne $Cache.ScanStamp) {
                    foreach ($candidate in $candidates) {
                        try {
                            $context = Invoke-ChatFC27Codec $Codec 'live-context' $candidate.FullName '' '' '' | ConvertFrom-Json
                        } catch {
                            $scanStamp = $null
                            continue
                        }
                        if ($context.save_uid -ceq $SaveUid) {
                            $file = $candidate
                            break
                        }
                    }
                }
            }
            if (!$file) { throw 'O arquivo configurado não existe. Selecione o save da carreira no agente.' }
            $stamp = $file.FullName + ':' + $file.LastWriteTimeUtc.Ticks + ':' + $file.Length + $readerStamp + $catalogStamp
            if ($SaveUid -and (!$Cache -or $Cache.Stamp -ne $stamp)) {
                $context = Invoke-ChatFC27Codec $Codec 'live-context' $file.FullName '' '' '' | ConvertFrom-Json
                if ($context.save_uid -cne $SaveUid) { throw 'career_mismatch' }
            }
            if (!$request -and $Cache -and $Cache.Stamp -eq $stamp) { $json = $Cache.Json }
            else { $json = Invoke-ChatFC27Codec $Codec 'snapshot' $file.FullName $Team $Career $CareerTeam }
            $base = ConvertFrom-Json -InputObject $json
            $game = @(Get-Process -Name FC27 -ErrorAction SilentlyContinue)
            if (!$SaveOnly -and $consent.ApplyChanges -and $game.Count -eq 1 -and $base.career -ceq $Career) {
                Sync-ChatFC27LiveOverall $http $siteUri $base $liveOveralls $SaveUid $game[0] $liveMorale
            }
            if ($overall -and !$request -and !$SaveOnly -and $consent.ApplyChanges -and $base.career -ceq $Career -and
                (Set-ChatFC27SavedOverall $Codec $file $base $overall)) {
                $file = Get-Item -LiteralPath $Save
                $stamp = $file.FullName + ':' + $file.LastWriteTimeUtc.Ticks + ':' + $file.Length + $readerStamp + $catalogStamp
                $json = Invoke-ChatFC27Codec $Codec 'snapshot' $file.FullName $Team $Career $CareerTeam
                $base = ConvertFrom-Json -InputObject $json
            } elseif (!$request -and $Cache -and $Cache.Stamp -eq $stamp -and $Cache.Revision -ceq $base.revision -and $Cache.SentAt -and
                ([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - [long]$Cache.SentAt) -lt 45) {
                return [pscustomobject]@{Stamp=$stamp;ScanStamp=$scanStamp;Json=$json;Club=$Cache.Club;Career=$Cache.Career;
                    ClubId=$Cache.ClubId;SentAt=$Cache.SentAt;Posted=$false;Error=$null;Revision=$Cache.Revision}
            }
            if ($base.game_messages -and !$captureLive) {
                $localization = Join-Path $env:LOCALAPPDATA 'ChatFC27/inbox-transcripts.json'
                $catalog = $null
                try {
                    $catalogFile = Get-Item -LiteralPath $localization -ErrorAction Stop
                    if ($catalogFile.Length -le 131072) {
                        $catalog = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($catalogFile.FullName))
                    }
                } catch {
                    # The optional file may be absent or being replaced.
                }
                if ($catalog -is [pscustomobject]) {
                    $verified = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
                    $conflicts = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
                    foreach ($message in $base.game_messages) {
                        $messageId = '{0}:{1}:{2}:{3}' -f $base.career, $message.player_id, $message.date, $message.key
                        $entry = $catalog.PSObject.Properties[$messageId]
                        if ($entry -and $entry.Name -ceq $messageId -and $entry.Value -is [string] -and
                            $entry.Value -cne $message.key -and $entry.Value.Trim() -and
                            [Text.Encoding]::UTF8.GetByteCount($entry.Value) -le 480) {
                            $message | Add-Member -NotePropertyName text -NotePropertyValue $entry.Value
                            if ($message.fixed_text -eq $true) {
                                if ($verified.ContainsKey($message.key) -and $verified[$message.key] -cne $entry.Value) {
                                    [void]$conflicts.Add($message.key)
                                }
                                $verified[$message.key] = $entry.Value
                            }
                        }
                    }
                    foreach ($message in $base.game_messages) {
                        if (!$message.text -and $message.fixed_text -eq $true -and
                            $verified.ContainsKey($message.key) -and !$conflicts.Contains($message.key)) {
                            $message | Add-Member -NotePropertyName text -NotePropertyValue $verified[$message.key]
                            $message | Add-Member -NotePropertyName text_source -NotePropertyValue 'verified_template'
                        }
                    }
                }
                $gameCatalog = $null
                try {
                    if ($gameCatalogAsset -and $gameCatalogAsset.Length -le 1048576) {
                        $gameCatalog = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($gameCatalogAsset.FullName))
                    }
                } catch {
                    # Text from confirmed messages remains available without a language catalog.
                }
                if ($gameCatalog.schema -eq 1) {
                    foreach ($message in $base.game_messages) {
                        if ($message.text) { continue }
                        $located = Resolve-ChatFC27InboxText $message $gameCatalog
                        if ($located) {
                            $message | Add-Member -NotePropertyName text -NotePropertyValue $located.Text
                            $message | Add-Member -NotePropertyName text_source -NotePropertyValue $located.Source
                        }
                    }
                }
            }
            $posted = $base
            if ($captureLive) {
                $diagnosticStage = 'live_context'
                $captureScript = Join-Path $ModuleDirectory 'live/capture.lua'
                $context = Invoke-ChatFC27Codec $Codec 'live-context' $file.FullName '' '' '' | ConvertFrom-Json
                $trigger = { Invoke-ChatFC27LiveHotkey $liveRoot $captureScript }
                $diagnosticStage = 'live_capture'
                $posted = Invoke-ChatFC27LiveCapture $base $request $liveRoot $trigger $context.save_uid
                # A save written during the capture is a different baseline.
                if ((Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -cne $base.revision) {
                    throw 'save_changed'
                }
            } elseif ($request) {
                $posted | Add-Member -NotePropertyName sync_request -NotePropertyValue $request.id -Force
                $posted | Add-Member -NotePropertyName sync_source -NotePropertyValue 'save' -Force
            }
            $diagnosticStage = 'upload'
            $body = $posted | ConvertTo-Json -Depth 32 -Compress
            $content = [Net.Http.StringContent]::new($body,[Text.Encoding]::UTF8,'application/json')
            try {
                $response = $http.PostAsync([Uri]::new($siteUri,'api.php?action=sync'),$content).GetAwaiter().GetResult()
                try {
                    if (!$response.IsSuccessStatusCode) { throw ('O servidor recusou a sincronização (HTTP ' + [int]$response.StatusCode + ').') }
                    $diagnosticStage = 'ack'
                    $result = ConvertFrom-Json -InputObject ($response.Content.ReadAsStringAsync().GetAwaiter().GetResult())
                    if ($result.revision -ne $posted.revision -or !$result.received) { throw 'O servidor não confirmou os dados enviados.' }
                    if ($request -and ($result.request_confirmed -cne $request.id -or
                        $result.source -cne $(if ($captureLive) {'live'} else {'save'}))) {
                        throw 'O servidor não confirmou a leitura solicitada. Confira o webapp.'
                    }
                    return [pscustomobject]@{Stamp=$stamp;ScanStamp=$scanStamp;Json=$json;Club=$posted.club.name;Career=$posted.career;
                        ClubId=$posted.club.id;SentAt=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds();Posted=$true;
                        Source=$(if ($captureLive) {'live'} else {'save'});Error=$null;SavePath=$file.FullName;Fired=$firedInGame;
                        Revision=$(if ($captureLive) {$Cache.Revision} else {$base.revision});
                        NewSave=(!$captureLive -and $base.revision -cne $Cache.Revision)}
                } finally { $response.Dispose() }
            } finally { $content.Dispose() }
        } catch {
            if (!$request) { throw }
            if ($_.Exception.Data['diagnostic_stage']) { $diagnosticStage = $_.Exception.Data['diagnostic_stage'] }
            $originalDiagnostic = @{stage=$diagnosticStage; code=(Get-ChatFC27DiagnosticCode $_.Exception)}
            $detail = $_.Exception.Message
            if ($detail -cnotin @('live_unavailable','live_unsafe','career_mismatch','read_failed','live_timeout','save_changed')) {
                $detail = 'read_failed'
            }
            # Report a failed live request without overwriting the last good data.
            $errorBody = [pscustomobject]@{career=$Career;sync_request=$request.id;source='error';detail=$detail;
                diagnostic_stage=$diagnosticStage;agent_version=$agentVersion} |
                ConvertTo-Json -Compress
            $diagnosticStage = 'ack'
            $content = [Net.Http.StringContent]::new($errorBody,[Text.Encoding]::UTF8,'application/json')
            try {
                $response = $http.PostAsync([Uri]::new($siteUri,'api.php?action=agent_result'),$content).GetAwaiter().GetResult()
                try {
                    if (!$response.IsSuccessStatusCode) { throw 'Não foi possível confirmar o resultado do pedido. Confira o webapp.' }
                    $ack = ConvertFrom-Json -InputObject ($response.Content.ReadAsStringAsync().GetAwaiter().GetResult())
                    if ($ack.request_confirmed -cne $request.id -or $ack.source -cne 'error') {
                        throw 'O servidor não confirmou o resultado do pedido. Confira o webapp.'
                    }
                } finally { $response.Dispose() }
            } finally { $content.Dispose() }
            # Keep the saved cache, including its last successfully sent time.
            return [pscustomobject]@{Stamp=$Cache.Stamp;Json=$Cache.Json;Club=$Cache.Club;Career=$Career;
                ClubId=$CareerTeam;SentAt=$Cache.SentAt;Posted=$false;Error=$detail;Fired=$firedInGame}
        }
    } catch {
        if ($originalDiagnostic) {
            Add-ChatFC27Diagnostic $diagnosticQueue $originalDiagnostic.stage $originalDiagnostic.code $agentVersion
        }
        if ($_.Exception.Data['diagnostic_stage']) { $diagnosticStage = $_.Exception.Data['diagnostic_stage'] }
        $code = Get-ChatFC27DiagnosticCode $_.Exception
        if ($diagnosticStage -eq 'save' -and !$file -and $code -eq 'agent_error') { $code = 'save_unavailable' }
        Add-ChatFC27Diagnostic $diagnosticQueue $diagnosticStage $code $agentVersion
        Send-ChatFC27Diagnostics $http $siteUri $diagnosticQueue
        throw
    } finally { $http.Dispose() }
}
