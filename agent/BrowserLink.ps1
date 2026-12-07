function New-ChatFC27LinkSecret {
    $random = [Security.Cryptography.RandomNumberGenerator]::Create()
    try {
        $bytes = [byte[]]::new(32)
        $random.GetBytes($bytes)
        return [BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant()
    } finally { $random.Dispose() }
}

function Get-ChatFC27LinkDigest([string]$Value) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::ASCII.GetBytes($Value))).Replace('-', '').ToLowerInvariant()
    } finally { $sha.Dispose() }
}

function New-ChatFC27BrowserLink([Uri]$Site) {
    $verifier = New-ChatFC27LinkSecret
    $state = New-ChatFC27LinkSecret
    $challenge = Get-ChatFC27LinkDigest $verifier
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    try {
        $listener.ExclusiveAddressUse = $true
        $listener.Start(4)
        $port = $listener.LocalEndpoint.Port
        $url = [UriBuilder]::new($Site)
        $url.Fragment = "connect_pc=$port&state=$state&challenge=$challenge"
        return [pscustomobject]@{ Listener = $listener; Port = $port; Url = $url.Uri.AbsoluteUri; State = $state; Verifier = $verifier }
    } catch {
        $listener.Stop()
        throw
    }
}

function Read-ChatFC27LinkCode($Stream, $Attempt) {
    # The loopback server serves one fixed callback. Bound both the header size and read time.
    $Stream.ReadTimeout = 1000
    $buffer = [byte[]]::new(8192)
    $length = 0
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($length -lt $buffer.Length -and $clock.ElapsedMilliseconds -lt 2000) {
        $read = $Stream.Read($buffer, $length, $buffer.Length - $length)
        if ($read -eq 0) { return }
        $length += $read
        $request = [Text.Encoding]::ASCII.GetString($buffer, 0, $length)
        if (!$request.Contains("`r`n`r`n")) { continue }
        $match = [regex]::Match($request, '\AGET /chatfc27/link\?code=([a-f0-9]{64})&state=([a-f0-9]{64}) HTTP/1\.[01]\r\n')
        $hostLine = "(?im)^Host: 127\.0\.0\.1:$($Attempt.Port)\r$"
        if ($match.Success -and $match.Groups[2].Value -ceq $Attempt.State -and $request -match $hostLine) {
            return $match.Groups[1].Value
        }
        return
    }
}

function Send-ChatFC27LinkPage($Stream, [Uri]$Site, [bool]$Linked) {
    $Stream.WriteTimeout = 1000
    if ($Linked) {
        $destination = [UriBuilder]::new($Site)
        if ($destination.Path -eq '/' -and $Site.Host -in @('chatfc27.com', 'www.chatfc27.com', 'teste.chatfc27.com')) {
            $destination.Path = '/webapp'
        }
        $destination.Fragment = ''
        $headers = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 303 See Other`r`nLocation: $($destination.Uri.AbsoluteUri)`r`nContent-Length: 0`r`nCache-Control: no-store`r`nReferrer-Policy: no-referrer`r`nConnection: close`r`n`r`n")
        $Stream.Write($headers, 0, $headers.Length)
        return
    }

    $heading = 'Vínculo não concluído'
    $message = 'Volte ao ChatFC27 no Windows para tentar novamente.'
    $nonce = New-ChatFC27LinkSecret
    $body = [Text.Encoding]::UTF8.GetBytes(@"
<!doctype html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>$heading | ChatFC27</title>
<style nonce="$nonce">
:root { color-scheme: dark; font: 100%/1.55 "Segoe UI", system-ui, sans-serif; }
* { box-sizing: border-box; }
body { margin: 0; min-height: 100vh; padding: 24px; display: grid; grid-template-columns: minmax(0, 1fr); place-items: center; background: #141414; color: #f7f7f7; }
main { width: min(100%, 34rem); padding: clamp(24px, 6vw, 48px); border-radius: 16px; background: #292929; box-shadow: 0 16px 48px #0005; }
h1 { margin: 0 0 12px; font-size: clamp(1.8rem, 5vw, 2.5rem); line-height: 1.12; letter-spacing: -.03em; text-wrap: balance; }
h1::before { content: ""; display: block; width: 32px; height: 4px; margin-bottom: 24px; border-radius: 2px; background: #fdd929; }
p { margin: 0; color: #dedede; }
.close-note { margin-top: 24px; padding-top: 16px; border-top: 1px solid #595959; color: #f7f7f7; font-weight: 600; }
</style>
</head>
<body>
<main>
<h1>$heading</h1>
<p>$message</p>
<p class="close-note">Você já pode fechar esta janela.</p>
</main>
</body>
</html>
"@)
    $headers = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html; charset=utf-8`r`nContent-Length: $($body.Length)`r`nCache-Control: no-store`r`nReferrer-Policy: no-referrer`r`nContent-Security-Policy: default-src 'none'; style-src 'nonce-$nonce'; frame-ancestors 'none'`r`nConnection: close`r`n`r`n")
    $Stream.Write($headers, 0, $headers.Length)
    $Stream.Write($body, 0, $body.Length)
}

function Invoke-ChatFC27LinkPost($Http, [Uri]$Site, [string]$Action, $Data) {
    $json = ConvertTo-Json -InputObject $Data -Compress -Depth 4
    $content = [Net.Http.StringContent]::new($json, [Text.Encoding]::UTF8, 'application/json')
    try {
        $response = $Http.PostAsync([Uri]::new($Site, ('api.php?action=' + $Action)), $content).GetAwaiter().GetResult()
        try {
            $value = $null
            try { $value = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult() | ConvertFrom-Json } catch {}
            return [pscustomobject]@{ Status = [int]$response.StatusCode; Ok = ($response.IsSuccessStatusCode -and $value.ok -eq $true); Error = $value.error }
        } finally { $response.Dispose() }
    } finally { $content.Dispose() }
}

function Complete-ChatFC27BrowserLink([Uri]$Site, $Attempt, [string]$Code, $Device) {
    if (!$Device.windows) { return @{ Error = 'device_required' } }
    Add-Type -AssemblyName System.Net.Http
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $token = New-ChatFC27LinkSecret
    $handler = [Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect = $false
    $http = [Net.Http.HttpClient]::new($handler)
    $http.Timeout = [TimeSpan]::FromSeconds(12)
    try {
        $data = @{ code = $Code; verifier = $Attempt.Verifier; device = $Device; agent_digest = (Get-ChatFC27LinkDigest $token) }
        try {
            $result = Invoke-ChatFC27LinkPost $http $Site 'agent_link_exchange' $data
            if ($result.Ok) { return @{ Token = $token } }
            if ($result.Status -ge 400 -and $result.Status -lt 500) { return @{ Error = $result.Error } }
        } catch [System.Management.Automation.MethodInvocationException] {}

        # If the exchange committed before the connection dropped, the same credential can prove it.
        $http.DefaultRequestHeaders.Authorization = [Net.Http.Headers.AuthenticationHeaderValue]::new('Bearer', $token)
        try {
            $result = Invoke-ChatFC27LinkPost $http $Site 'agent_pair' @{ device = $Device }
            if ($result.Ok) { return @{ Token = $token } }
        } catch [System.Management.Automation.MethodInvocationException] {}
        return @{ Error = 'link_unavailable' }
    } finally { $http.Dispose() }
}

function Wait-ChatFC27BrowserLink([Uri]$Site, $Attempt, [string]$ModuleDirectory, [int]$TimeoutSeconds = 300) {
    . (Join-Path $ModuleDirectory 'Sync.ps1')
    $clock = [Diagnostics.Stopwatch]::StartNew()
    try {
        while (($remaining = $TimeoutSeconds * 1000 - [int]$clock.ElapsedMilliseconds) -gt 0) {
            $accept = $Attempt.Listener.AcceptTcpClientAsync()
            if (!$accept.Wait($remaining)) { break }
            $client = $accept.GetAwaiter().GetResult()
            try {
                $stream = $client.GetStream()
                $code = $null
                try { $code = Read-ChatFC27LinkCode $stream $Attempt } catch [System.IO.IOException] {} catch [System.Management.Automation.MethodInvocationException] {}
                if (!$code) { continue }
                $Attempt.Listener.Stop()
                $result = Complete-ChatFC27BrowserLink $Site $Attempt $code (Get-ChatFC27WindowsDevice $Site)
                try { Send-ChatFC27LinkPage $stream $Site ([bool]$result.Token) } catch [System.Management.Automation.MethodInvocationException] {}
                return $result
            } finally { $client.Dispose() }
        }
        return @{ Error = 'link_timeout' }
    } finally { $Attempt.Listener.Stop() }
}
