function Get-ChatFC27AgentVersion([string]$ModuleDirectory) {
    $path = Join-Path $ModuleDirectory 'agent-version.txt'
    $version = [string](Get-Content -LiteralPath $path -Raw -ErrorAction SilentlyContinue)
    if ($version -and $version.Trim() -cmatch '^[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}$') { return $version.Trim() }
    return ''
}

function Get-ChatFC27DiagnosticQueue([Uri]$Site, [string]$Token) {
    if ($Token -cnotmatch '^[a-f0-9]{64}$' -or !$env:LOCALAPPDATA) { return }
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $scope = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Site.AbsoluteUri + '|' + $Token)))
        return Join-Path $env:LOCALAPPDATA ('ChatFC27/diagnostics/' + $scope.Replace('-', '').ToLowerInvariant())
    } finally { $sha.Dispose() }
}

function Add-ChatFC27Diagnostic($Queue, [string]$Stage, [string]$Code, [string]$Version) {
    if (!$Queue) { return }
    try {
        [void][IO.Directory]::CreateDirectory($Queue)
        $event = [Guid]::NewGuid().ToString('N')
        $entry = @{event=$event; stage=$Stage; code=$Code; version=$Version;
            observed_at=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds()} | ConvertTo-Json -Compress
        $path = Join-Path $Queue ($event + '.json')
        [IO.File]::WriteAllText($path + '.tmp', $entry)
        [IO.File]::Move($path + '.tmp', $path)
        $files = @(Get-ChildItem -LiteralPath $Queue -File -Filter '*.json' | Sort-Object LastWriteTimeUtc -Descending)
        $cutoff = [DateTime]::UtcNow.AddDays(-30)
        $files | Select-Object -Skip 50 | Remove-Item -ErrorAction SilentlyContinue
        $files | Where-Object { $_.LastWriteTimeUtc -lt $cutoff } | Remove-Item -ErrorAction SilentlyContinue
    } catch {
        # Diagnostics must not change synchronization or setup results.
    }
}

function Send-ChatFC27Diagnostics($Http, [Uri]$Site, $Queue) {
    if (!$Queue -or !(Test-Path -LiteralPath $Queue -PathType Container)) { return }
    try {
        $files = Get-ChildItem -LiteralPath $Queue -File -Filter '*.json' |
            Sort-Object LastWriteTimeUtc | Select-Object -First 5
        $deadline = [Threading.CancellationTokenSource]::new(2200)
        try {
            foreach ($file in $files) {
                if ($file.Length -gt 1024 -or $file.LastWriteTimeUtc -lt [DateTime]::UtcNow.AddDays(-30)) {
                    Remove-Item -LiteralPath $file.FullName -ErrorAction SilentlyContinue
                    continue
                }
                $content = [Net.Http.StringContent]::new([IO.File]::ReadAllText($file.FullName), [Text.Encoding]::UTF8, 'application/json')
                try {
                    $response = $Http.PostAsync([Uri]::new($Site, 'api.php?action=agent_diagnostic'),
                        $content, $deadline.Token).GetAwaiter().GetResult()
                    try {
                        if (!$response.IsSuccessStatusCode -and [int]$response.StatusCode -ne 400) { break }
                        Remove-Item -LiteralPath $file.FullName -ErrorAction SilentlyContinue
                    } finally { $response.Dispose() }
                } finally { $content.Dispose() }
            }
        } finally { $deadline.Dispose() }
    } catch {
        # Retain events for the next connection attempt.
    }
}

function Get-ChatFC27DiagnosticCode($Exception) {
    $cause = $Exception.GetBaseException()
    if ($cause -is [Net.Http.HttpRequestException] -or $cause -is [Net.WebException] -or $cause -is [Net.Sockets.SocketException] -or
        $cause -is [OperationCanceledException]) { return 'network_error' }
    if ($Exception.Message -cin @('save_unavailable','career_mismatch','save_changed','live_unavailable',
        'live_unsafe','live_timeout','read_failed')) { return $Exception.Message }
    return 'agent_error'
}
