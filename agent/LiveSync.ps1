# Local file transport for the read-only Live Editor capture. No web credentials
# enter this directory or the game. The caller owns polling and HTTP posting.
function Test-ChatFC27Integer($Value, [long]$Low, [long]$High) {
    return ($Value -is [int] -or $Value -is [long]) -and $Value -ge $Low -and $Value -le $High
}

function Get-ChatFC27LiveEditorDataDir {
    param(
        [string]$RegistryPath = 'HKLM:\SOFTWARE\Live Editor\FC 27',
        [string]$FallbackDir = ''
    )
    if (Test-Path -LiteralPath 'Env:CHATFC27_LIVE_EDITOR_DATA_DIR') {
        $override = ([string]$env:CHATFC27_LIVE_EDITOR_DATA_DIR).Trim()
        if (!$override -or $override -ieq 'none' -or $override -ieq 'off') { return $null }
        return $override
    }
    foreach ($path in @($RegistryPath, 'HKLM:\SOFTWARE\WOW6432Node\Live Editor\FC 27')) {
        if (!$path) { continue }
        try {
            $entry = Get-ItemProperty -LiteralPath $path -Name 'Data Dir' -ErrorAction Stop
            $dir = ([string]$entry.'Data Dir').Trim()
            if ($dir -and (Test-Path -LiteralPath $dir -PathType Container)) { return $dir }
        } catch {}
    }
    if (!$FallbackDir) {
        $systemRoot = if ($env:SystemRoot) { [IO.Path]::GetPathRoot($env:SystemRoot) } else { 'C:\' }
        $FallbackDir = Join-Path $systemRoot 'FC 27 Live Editor'
    }
    if ($FallbackDir -and (Test-Path -LiteralPath (Join-Path $FallbackDir 'lua') -PathType Container)) {
        return $FallbackDir
    }
    return $null
}

# Removes the Live Editor autorun script when the user turns the option off in the setup wizard.
function Remove-ChatFC27LiveAutorun {
    param([string]$RegistryPath = 'HKLM:\SOFTWARE\Live Editor\FC 27', [string]$FallbackDir = '')
    $dataDir = Get-ChatFC27LiveEditorDataDir -RegistryPath $RegistryPath -FallbackDir $FallbackDir
    if (!$dataDir) { return $false }
    $destination = Join-Path $dataDir 'lua/autorun/chatfc27-apply-overall.lua'
    if (!(Test-Path -LiteralPath $destination -PathType Leaf)) { return $false }
    try { [IO.File]::Delete($destination); return $true } catch { return $false }
}

function Sync-ChatFC27LiveAutorun {
    param(
        [string]$ModuleDirectory,
        [string]$DataDir = '',
        [string]$RegistryPath = 'HKLM:\SOFTWARE\Live Editor\FC 27',
        [string]$FallbackDir = ''
    )
    if (!$ModuleDirectory) { return $null }
    $source = Join-Path $ModuleDirectory 'live/apply-overall.lua'
    if (!(Test-Path -LiteralPath $source -PathType Leaf)) { return $null }
    if (!$DataDir) {
        $DataDir = Get-ChatFC27LiveEditorDataDir -RegistryPath $RegistryPath -FallbackDir $FallbackDir
    }
    if (!$DataDir -or !(Test-Path -LiteralPath $DataDir -PathType Container)) { return $null }
    $autorunDir = Join-Path $DataDir 'lua/autorun'
    $destination = Join-Path $autorunDir 'chatfc27-apply-overall.lua'
    try {
        [void][IO.Directory]::CreateDirectory($autorunDir)
        $sourceHash = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash
        if (Test-Path -LiteralPath $destination -PathType Leaf) {
            $destHash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash
            if ($destHash -ceq $sourceHash) {
                return [pscustomobject]@{Installed=$true;Updated=$false;Path=$destination}
            }
        }
        $temporary = Join-Path $autorunDir ('.chatfc27-autorun-' + [guid]::NewGuid().ToString('N') + '.tmp')
        $backup = $temporary + '.bak'
        try {
            [IO.File]::Copy($source, $temporary, $true)
            if ([IO.File]::Exists($destination)) {
                [IO.File]::Replace($temporary, $destination, $backup)
            } else {
                [IO.File]::Move($temporary, $destination)
            }
        } finally {
            if ([IO.File]::Exists($temporary)) { [IO.File]::Delete($temporary) }
            if ([IO.File]::Exists($backup)) { [IO.File]::Delete($backup) }
        }
        return [pscustomobject]@{Installed=$true;Updated=$true;Path=$destination}
    } catch {
        return [pscustomobject]@{Installed=$false;Updated=$false;Path=$destination;Error=$_.Exception.Message}
    }
}

function Test-ChatFC27OverallTarget($Change) {
    if (!(Test-ChatFC27Integer $Change.current 40 99) -or !(Test-ChatFC27Integer $Change.target 40 99)) {
        return $false
    }
    return $Change.target -lt $Change.current -or
        ($Change.adjustment -is [bool] -and $Change.adjustment -and
            $Change.target -gt $Change.current -and ($Change.target - $Change.current) -le 5)
}

function Invoke-ChatFC27LiveHotkey {
    param([string]$Root, [string]$CaptureScript)
    # This record is written only after configuring and testing the Lua hotkey.
    # Merely placing a Lua script in the data directory does not install a trigger.
    $configPath = Join-Path $Root 'hotkey.json'
    if (!(Test-Path -LiteralPath $configPath -PathType Leaf)) { throw 'live_unavailable' }
    $info = Get-Item -LiteralPath $configPath
    if ($info.Length -gt 4096) { throw 'live_unavailable' }
    try { $config = [IO.File]::ReadAllText($configPath) | ConvertFrom-Json -ErrorAction Stop }
    catch { throw 'live_unavailable' }
    if ($config.version -ne 1 -or $config.verified -cne $true -or
        !(Test-ChatFC27Integer $config.key 112 135) -or
        $config.script_sha256 -cnotmatch '^[a-f0-9]{64}$' -or
        !(Test-Path -LiteralPath $CaptureScript -PathType Leaf) -or
        (Get-FileHash -LiteralPath $CaptureScript -Algorithm SHA256).Hash.ToLowerInvariant() -cne $config.script_sha256) {
        throw 'live_unavailable'
    }
    $game = @(Get-Process -Name FC27 -ErrorAction SilentlyContinue)
    if ($game.Count -ne 1 -or $game[0].MainWindowHandle -eq [IntPtr]::Zero) { throw 'live_unavailable' }
    if (!('ChatFC27.LiveKeyboard' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace ChatFC27 {
    public static class LiveKeyboard {
        [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public INPUTUNION u; }
        [StructLayout(LayoutKind.Explicit)] struct INPUTUNION {
            [FieldOffset(0)] public KEYBDINPUT keyboard;
            [FieldOffset(0)] public MOUSEINPUT mouse;
        }
        [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT {
            public ushort key, scan; public uint flags, time; public UIntPtr extra;
        }
        [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT {
            public int x,y; public uint data,flags,time; public UIntPtr extra;
        }
        [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
        [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
        [DllImport("user32.dll")] static extern bool IsIconic(IntPtr window);
        [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr window, int command);
        [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint n, INPUT[] input, int size);
        static IntPtr previous, target;
        public static bool Send(IntPtr game, ushort key) {
            foreach (int held in new int[]{16,17,18,key}) if ((GetAsyncKeyState(held) & 0x8000)!=0) return false;
            previous=GetForegroundWindow(); target=game;
            if(IsIconic(game)) ShowWindowAsync(game,9);
            if(GetForegroundWindow()!=game) {
                SetForegroundWindow(game);
                System.Threading.Thread.Sleep(100);
            }
            if(GetForegroundWindow()!=game) return false;
            var press = new INPUT {type=1, u=new INPUTUNION{keyboard=new KEYBDINPUT{key=key}}};
            var release = new INPUT {type=1, u=new INPUTUNION{keyboard=new KEYBDINPUT{key=key,flags=2}}};
            // Keep down through at least one render frame; some games poll keys.
            if(SendInput(1,new[]{press},Marshal.SizeOf(typeof(INPUT)))!=1) return false;
            System.Threading.Thread.Sleep(120);
            return SendInput(1,new[]{release},Marshal.SizeOf(typeof(INPUT)))==1;
        }
        public static void Restore() {
            // Do not steal focus if the user has switched windows meanwhile.
            if(previous!=IntPtr.Zero && previous!=target && GetForegroundWindow()==target) SetForegroundWindow(previous);
            previous=IntPtr.Zero; target=IntPtr.Zero;
        }
    }
}
'@
    }
    if (![ChatFC27.LiveKeyboard]::Send($game[0].MainWindowHandle,[ushort]$config.key)) { throw 'live_unavailable' }
}

function Write-ChatFC27LiveRequest {
    param([string]$Root, [object]$Value, [string]$Name = 'request.json')
    [void][IO.Directory]::CreateDirectory($Root)
    $temporary = Join-Path $Root ('request.' + [guid]::NewGuid().ToString('N') + '.tmp')
    $backup = $temporary + '.bak'
    $destination = Join-Path $Root $Name
    try {
        $json = $Value | ConvertTo-Json -Compress -Depth 8
        [IO.File]::WriteAllText($temporary, $json, [Text.UTF8Encoding]::new($false))
        if ([IO.File]::Exists($destination)) {
            [IO.File]::Replace($temporary, $destination, $backup)
        } else { [IO.File]::Move($temporary, $destination) }
    } finally {
        if ([IO.File]::Exists($temporary)) { [IO.File]::Delete($temporary) }
        if ([IO.File]::Exists($backup)) { [IO.File]::Delete($backup) }
    }
}

function Sync-ChatFC27LiveOverall {
    param($Http, [Uri]$Site, $Base, $Changes, [string]$SaveUid, $Game, $MoraleChanges)
    if ($SaveUid -cnotmatch '^[a-f0-9]{31}$') { return }
    $root = Join-Path $env:LOCALAPPDATA 'ChatFC27/live'
    $requestPath = Join-Path $root 'overall-request.json'
    $responsePath = Join-Path $root 'overall-response.json'
    $entries = @()
    $targets = @{}
    foreach ($entry in @($Changes)) {
        if ($entry.revision -cne $Base.revision -or
            !(Test-ChatFC27Integer $entry.player_id 2 500001) -or
            !(Test-ChatFC27OverallTarget $entry) -or $targets.ContainsKey([long]$entry.player_id)) { continue }
        $item = [pscustomobject]@{player_id=[long]$entry.player_id;current=[int]$entry.current;target=[int]$entry.target}
        if ($entry.adjustment -eq $true) { $item | Add-Member -NotePropertyName adjustment -NotePropertyValue $true }
        $entries += $item
        $targets[[long]$entry.player_id] = [int]$entry.target
    }
    $morale = @{}
    foreach ($job in @($MoraleChanges)) {
        if ($job.revision -ceq $Base.revision -and (Test-ChatFC27Integer $job.player_id 2 500001) -and
            $job.request_id -cmatch '^[a-f0-9-]{36}$') {
            $morale[[long]$job.player_id] = [string]$job.request_id
        }
    }
    $moraleEntries = @($morale.GetEnumerator() | Sort-Object Key | ForEach-Object {
        [pscustomobject]@{player_id=$_.Key;request_id=$_.Value}
    })
    if (!$entries.Count -and !$morale.Count) {
        if ([IO.File]::Exists($requestPath)) { [IO.File]::Delete($requestPath) }
        if ([IO.File]::Exists($responsePath)) { [IO.File]::Delete($responsePath) }
        return
    }
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $session = [string]$Game.Id
    try { $session += ':' + $Game.StartTime.ToUniversalTime().Ticks } catch {}
    $previous = $null
    if ([IO.File]::Exists($requestPath)) {
        try { $previous = [IO.File]::ReadAllText($requestPath) | ConvertFrom-Json } catch {}
    }
    $matches = $previous -and $previous.game_session -ceq $session -and $previous.career -ceq $Base.career -and
        $previous.revision -ceq $Base.revision -and $previous.save_uid -ceq $SaveUid
    if ([IO.File]::Exists($responsePath) -and (Get-Item -LiteralPath $responsePath).Length -le 32768) {
        $receipt = $null
        try { $receipt = [IO.File]::ReadAllText($responsePath) | ConvertFrom-Json } catch {}
        if ($matches -and $receipt -and $receipt.version -eq 1 -and $receipt.nonce -ceq $previous.nonce -and
            $receipt.team -eq ([long]$Base.club.id - 2) -and $receipt.save_uid -ceq $SaveUid -and
            (Test-ChatFC27Integer $receipt.captured_at ([Math]::Max($previous.requested_at, $now - 90)) ($now + 5))) {
            $observed = @()
            $seen = [Collections.Generic.HashSet[long]]::new()
            foreach ($player in @($receipt.players)) {
                if ((Test-ChatFC27Integer $player.player_id 2 500001) -and
                    (Test-ChatFC27Integer $player.rating 40 99) -and
                    $targets[[long]$player.player_id] -eq $player.rating -and $seen.Add([long]$player.player_id)) {
                    $observed += [pscustomobject]@{player_id=[long]$player.player_id;rating=[int]$player.rating}
                }
            }
            $dispatched = @()
            $seen.Clear()
            foreach ($player in @($receipt.morale)) {
                if ((Test-ChatFC27Integer $player.player_id 2 500001) -and $player.request_id -and
                    $morale[[long]$player.player_id] -ceq $player.request_id -and $seen.Add([long]$player.player_id)) {
                    $dispatched += [pscustomobject]@{player_id=[long]$player.player_id;request_id=[string]$player.request_id}
                }
            }
            $results = @{agent_overall=$observed;agent_morale=$dispatched}
            foreach ($action in $results.Keys) {
                if (!$results[$action].Count) { continue }
                $payload = @{career=$Base.career;revision=$Base.revision;captured_at=$receipt.captured_at;players=$results[$action]} |
                    ConvertTo-Json -Depth 5 -Compress
                $body = [Net.Http.StringContent]::new($payload,[Text.Encoding]::UTF8,'application/json')
                try {
                    $result = $Http.PostAsync([Uri]::new($Site,('api.php?action=' + $action)),$body).GetAwaiter().GetResult()
                    try {
                        if (!$result.IsSuccessStatusCode -and $result.StatusCode -ne [Net.HttpStatusCode]::Conflict) {
                            throw ('O servidor recusou o retorno do jogo (HTTP ' + [int]$result.StatusCode + ').')
                        }
                    } finally { $result.Dispose() }
                } finally { $body.Dispose() }
            }
        }
        [IO.File]::Delete($responsePath)
    }
    $sameEntries = ($entries | ConvertTo-Json -Compress) -ceq ($previous.changes | ConvertTo-Json -Compress)
    $sameMorale = ($moraleEntries | ConvertTo-Json -Compress) -ceq ($previous.morale | ConvertTo-Json -Compress)
    if ($matches -and $sameEntries -and $sameMorale -and $previous.requested_at -ge ($now - 25)) { return }
    Write-ChatFC27LiveRequest $root ([pscustomobject]@{
        version=1; nonce=[guid]::NewGuid().ToString('N'); game_session=$session; career=$Base.career;
        revision=$Base.revision; requested_at=$now; team=([long]$Base.club.id - 2); save_uid=$SaveUid;
        changes=$entries; morale=$moraleEntries
    }) 'overall-request.json'
}

function Read-ChatFC27LiveResponse {
    param([string]$Path, [object]$Request)
    $file = Get-Item -LiteralPath $Path -ErrorAction Stop
    if ($file.Length -gt 1048576 -or $file.Length -lt 2) {
        throw (New-ChatFC27LiveReadError 'live_response_file')
    }
    try { $response = [IO.File]::ReadAllText($file.FullName) | ConvertFrom-Json -ErrorAction Stop }
    catch { throw (New-ChatFC27LiveReadError 'live_response_decode') }
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    if ($response.version -ne 1 -or $response.request_id -cne $Request.request_id -or
        $response.nonce -cne $Request.nonce -or $response.career -cne $Request.career -or
        $response.base_revision -cne $Request.base_revision -or
        !(Test-ChatFC27Integer $response.captured_at 1 ([long]::MaxValue)) -or
        $response.captured_at -lt $Request.requested_at -or $response.captured_at -gt ($now + 5) -or
        ($now - $response.captured_at) -gt 60) { throw (New-ChatFC27LiveReadError 'live_response_metadata') }
    if ($response.status -eq 'error') {
        if ($response.detail -cin @('live_unavailable','live_unsafe','career_mismatch','read_failed','live_timeout')) {
            if ($response.detail -ceq 'read_failed') { throw (New-ChatFC27LiveReadError 'live_game_read') }
            throw [string]$response.detail
        }
        throw (New-ChatFC27LiveReadError 'live_response_metadata')
    }
    if ($response.status -cne 'ok' -or $response.team -ne $Request.expected_team) { throw 'career_mismatch' }
    if ($response.save_uid -cne $Request.expected_save_uid) { throw 'career_mismatch' }
    return $response
}

function New-ChatFC27LiveReadError([string]$Stage) {
    $errorDetail = [InvalidOperationException]::new('read_failed')
    $errorDetail.Data['diagnostic_stage'] = $Stage
    return $errorDetail
}

function Merge-ChatFC27LiveCapture {
    param([object]$Base, [object]$Capture, [object]$Request)
    # Always start with a copy. The periodic save cache must never contain live data.
    $snapshot = $Base | ConvertTo-Json -Depth 32 -Compress | ConvertFrom-Json
    if ($snapshot.career -cne $Request.career -or $snapshot.revision -cne $Request.base_revision -or
        [long]$snapshot.club.id -ne ([long]$Capture.team + 2)) { throw 'career_mismatch' }
    $fields = [Collections.Generic.List[string]]::new()
    if ($null -ne $Capture.players) {
        $players = @($Capture.players)
        if ($players.Count -lt 1 -or $players.Count -gt 200) { throw 'read_failed' }
        $seen = [Collections.Generic.HashSet[long]]::new()
        $mapped = @()
        foreach ($player in $players) {
            if (!(Test-ChatFC27Integer $player.player_id 1 500000) -or
                !(Test-ChatFC27Integer $player.jersey 1 199) -or
                !(Test-ChatFC27Integer $player.rating 0 99)) { throw 'read_failed' }
            $id = [long]$player.player_id + 1
            if ($player.player_id -lt 1 -or $player.player_id -gt 500000 -or !$seen.Add($id) -or
                $player.jersey -lt 1 -or $player.jersey -gt 199 -or $player.rating -lt 0 -or $player.rating -gt 99 -or
                $player.name -isnot [string] -or !$player.name.Trim() -or $player.name.Length -gt 160 -or
                $player.name -match '[\x00-\x1F\x7F]') { throw 'read_failed' }
            $mapped += [pscustomobject]@{id=$id;name=$player.name;jersey=[int]$player.jersey;rating=[int]$player.rating}
        }
        $snapshot.players = $mapped
        $fields.Add('players')
    }
    if ($null -ne $Capture.ratings) {
        $ratings = @($Capture.ratings)
        if ($ratings.Count -gt 2000) { throw 'read_failed' }
        $byDate = @{}
        $invalidDates = [Collections.Generic.HashSet[string]]::new()
        $seen = [Collections.Generic.HashSet[string]]::new()
        foreach ($rating in $ratings) {
            if (!(Test-ChatFC27Integer $rating.player_id 0 500000) -or
                !(Test-ChatFC27Integer $rating.date 20080101 21201231) -or
                !(Test-ChatFC27Integer $rating.rating -1 100) -or
                !(Test-ChatFC27Integer $rating.minutes -1 140)) { throw 'read_failed' }
            $date = [datetime]::MinValue
            if (![datetime]::TryParseExact([string]$rating.date,'yyyyMMdd',[Globalization.CultureInfo]::InvariantCulture,
                    [Globalization.DateTimeStyles]::None,[ref]$date)) { throw 'read_failed' }
            $iso = $date.ToString('yyyy-MM-dd')
            $id = [long]$rating.player_id + 1
            $player = @($snapshot.players | Where-Object { $_.id -eq $id })
            if ($rating.rating -lt 0 -or $rating.rating -gt 10 -or $rating.minutes -lt 0 -or $rating.minutes -gt 140 -or
                !$seen.Add($iso + ':' + $id)) { [void]$invalidDates.Add($iso); continue }
            if ($player.Count -ne 1) { continue }
            if (!$byDate.ContainsKey($iso)) { $byDate[$iso] = @() }
            $byDate[$iso] += [pscustomobject]@{id=$id;name=$player[0].name;rating=[int]$rating.rating;minutes=[int]$rating.minutes}
        }
        # The source has no fixture IDs. Only enrich one already verified fixture
        # on a date; never invent a played fixture or delete the saved calendar.
        if ($snapshot.match_history) {
            foreach ($match in @($snapshot.match_history.matches)) {
                $sameDay = @($snapshot.match_history.matches | Where-Object { $_.date -eq $match.date })
                if ($sameDay.Count -eq 1 -and !$invalidDates.Contains([string]$match.date) -and $byDate.ContainsKey($match.date)) {
                    $match.ratings = @($byDate[$match.date])
                }
            }
        }
        $fields.Add('ratings')
    }
    if ($null -ne $Capture.date) {
        $gameDate = [datetime]::MinValue
        if (!(Test-ChatFC27Integer $Capture.date 20000101 21201231) -or
            ![datetime]::TryParseExact([string]$Capture.date, 'yyyyMMdd', [Globalization.CultureInfo]::InvariantCulture,
                [Globalization.DateTimeStyles]::None, [ref]$gameDate)) { throw 'read_failed' }
        $snapshot | Add-Member -NotePropertyName game_date -NotePropertyValue ($gameDate.ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture)) -Force
        $fields.Add('game_date')
    }
    if (!$fields.Count) { throw 'read_failed' }
    $snapshot | Add-Member -NotePropertyName sync_source -NotePropertyValue 'live' -Force
    $snapshot | Add-Member -NotePropertyName sync_request -NotePropertyValue $Request.request_id -Force
    $snapshot | Add-Member -NotePropertyName sync_base_revision -NotePropertyValue $Request.base_revision -Force
    $snapshot | Add-Member -NotePropertyName sync_captured_at -NotePropertyValue $Capture.captured_at -Force
    $snapshot | Add-Member -NotePropertyName sync_fields -NotePropertyValue @($fields.ToArray()) -Force
    $snapshot.revision = ''
    $raw = [Text.Encoding]::UTF8.GetBytes(($snapshot | ConvertTo-Json -Depth 32 -Compress))
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $snapshot.revision = [BitConverter]::ToString($sha.ComputeHash($raw)).Replace('-','').ToLowerInvariant() }
    finally { $sha.Dispose() }
    return $snapshot
}

function Invoke-ChatFC27LiveCapture {
    param([object]$Base, [object]$Pending, [string]$Root,
        [scriptblock]$Trigger, [string]$SaveUid, [int]$TimeoutSeconds = 18)
    if ($Pending.id -cnotmatch '^[a-f0-9]{32}$' -or $Base.career -cnotmatch '^[a-f0-9]{64}$' -or
        $Base.revision -cnotmatch '^[a-f0-9]{64}$' -or $Pending.base_revision -cne $Base.revision) { throw 'save_changed' }
    if ($SaveUid -cnotmatch '^[a-f0-9]{31}$') { throw 'career_mismatch' }
    $request = [pscustomobject]@{version=1;request_id=$Pending.id;nonce=[guid]::NewGuid().ToString('N');
        career=$Base.career;base_revision=$Base.revision;requested_at=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds();
        expected_team=([long]$Base.club.id - 2);expected_save_uid=$SaveUid}
    $mutex = [Threading.Mutex]::new($false,'Local\ChatFC27.LiveCapture')
    $locked = $false
    $responsePath = Join-Path $Root ('response_' + $request.nonce + '.json')
    try {
        try { $locked = $mutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $locked = $true }
        if (!$locked) { throw 'live_unavailable' }
        Write-ChatFC27LiveRequest $Root $request
        if (!$Trigger) { throw 'live_unavailable' }
        & $Trigger
        $timer = [Diagnostics.Stopwatch]::StartNew()
        while ($timer.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
            if ([IO.File]::Exists($responsePath)) {
                $capture = Read-ChatFC27LiveResponse $responsePath $request
                try { return Merge-ChatFC27LiveCapture $Base $capture $request }
                catch {
                    $_.Exception.Data['diagnostic_stage'] = 'live_response_fields'
                    throw
                }
            }
            Start-Sleep -Milliseconds 100
        }
        throw 'live_timeout'
    } finally {
        if ($locked) {
            if ('ChatFC27.LiveKeyboard' -as [type]) { [ChatFC27.LiveKeyboard]::Restore() }
            # Only this request's artifacts are removed, never a wildcard path.
            foreach ($path in @($responsePath,(Join-Path $Root 'request.json'))) {
                if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
            }
            $mutex.ReleaseMutex()
        }
        $mutex.Dispose()
    }
}
