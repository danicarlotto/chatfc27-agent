param(
    [switch]$Once,
    [switch]$SaveOnly,
    [switch]$ShowConfig,
    [switch]$ConnectAccount,
    [string]$SavePath,
    [string]$TeamId,
    [string]$CareerId,
    [string]$CareerClub
)

$ErrorActionPreference = 'Stop'
# Prefer the current PowerShell's built-in modules over inherited paths from
# other PowerShell versions, so the saved Windows token can be decrypted.
$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules') + [IO.Path]::PathSeparator + $env:PSModulePath
Import-Module ([IO.Path]::Combine($PSHOME, 'Modules', 'Microsoft.PowerShell.Security', 'Microsoft.PowerShell.Security.psd1'))
$codec = Join-Path $PSScriptRoot 'chatfc27-codec.exe'
if (!(Test-Path -LiteralPath $codec -PathType Leaf)) {
    $codec = Join-Path $PSScriptRoot 'target/release/chatfc27-codec.exe'
}

$sync = {
    param($Codec, $Site, $Save, $Team, $Token, $Cache, $Career, $CareerTeam, $ModuleDirectory, $SaveOnly, $SaveUid)
    . (Join-Path $ModuleDirectory 'Sync.ps1')
    Invoke-ChatFC27Sync $Codec $Site $Save $Team $Token $Cache $Career $CareerTeam $ModuleDirectory $SaveOnly $SaveUid
}

$siteUrl = 'https://chatfc27.com/'
$settingsFolder = Join-Path $env:LOCALAPPDATA 'ChatFC27'
$settingsFile = Join-Path $settingsFolder 'settings.json'
$script:settings = $null
$script:job = $null
$script:jobResult = $null
$script:cache = $null
if (Test-Path -LiteralPath $settingsFile) {
    try {
        $script:settings = Get-Content -Raw -LiteralPath $settingsFile | ConvertFrom-Json
        if ($script:settings.site -ne $siteUrl) { $script:settings.token = $null }
    } catch {}
}

if ($Once) {
    if (!$SavePath -and $script:settings) { $SavePath = $script:settings.save }
    if (!$TeamId -and $script:settings) { $TeamId = $script:settings.team }
    if (!$CareerId -and $script:settings) { $CareerId = $script:settings.career }
    if (!$CareerClub -and $script:settings) { $CareerClub = $script:settings.careerClub }
    $token = if ($env:CHATFC27_AGENT_TOKEN) { $env:CHATFC27_AGENT_TOKEN }
             elseif ($script:settings -and $script:settings.token) {
                 [Net.NetworkCredential]::new('', (ConvertTo-SecureString $script:settings.token)).Password
             } else { $null }
    $saveUid = if ($SavePath -ieq $script:settings.save) { $script:settings.saveUid } else { '' }
    $one = & $sync $codec $siteUrl $SavePath $TeamId $token $null $CareerId $CareerClub $PSScriptRoot $SaveOnly.IsPresent $saveUid
    if ($one.Error) { throw ('A leitura do jogo falhou (' + $one.Error + '). Veja a orientação no webapp.') }
    $one.Club
    return
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
. (Join-Path $PSScriptRoot 'BrowserLink.ps1')
. (Join-Path $PSScriptRoot 'LiveSync.ps1')
. (Join-Path $PSScriptRoot 'Diagnostics.ps1')
[Windows.Forms.Application]::EnableVisualStyles()
$connectSignal = [Threading.EventWaitHandle]::new($false, [Threading.EventResetMode]::AutoReset, 'Local\ChatFC27.Connect')
$created = $false
$mutex = [Threading.Mutex]::new($true, 'Local\ChatFC27.Tray', [ref]$created)
if (!$created) {
    if ($ConnectAccount) { [void]$connectSignal.Set() }
    $connectSignal.Dispose()
    $mutex.Dispose()
    return
}

function Write-SettingsAtomic($value) {
    [void](New-Item -ItemType Directory -Path $settingsFolder -Force)
    $suffix = [guid]::NewGuid().ToString('N')
    $temporary = $settingsFile + '.' + $suffix + '.tmp'
    $backup = $settingsFile + '.' + $suffix + '.bak'
    $replaced = $false
    try {
        $value | ConvertTo-Json | Set-Content -LiteralPath $temporary -Encoding UTF8
        if (Test-Path -LiteralPath $settingsFile) {
            [IO.File]::Replace($temporary, $settingsFile, $backup)
            $replaced = $true
        } else {
            [IO.File]::Move($temporary, $settingsFile)
        }
    } finally {
        if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary -ErrorAction SilentlyContinue }
        if ($replaced -and (Test-Path -LiteralPath $backup)) { Remove-Item -LiteralPath $backup -ErrorAction SilentlyContinue }
    }
}

$tray = [Windows.Forms.NotifyIcon]::new()
$iconPath = Join-Path $PSScriptRoot 'ChatFC27.ico'
if (Test-Path -LiteralPath $iconPath) {
    try { $tray.Icon = [Drawing.Icon]::new($iconPath) } catch { $tray.Icon = [Drawing.SystemIcons]::Information }
} else {
    $tray.Icon = [Drawing.SystemIcons]::Information
}
$siteHost = ([uri]$siteUrl).Host
$tray.Text = 'ChatFC27 - ' + $siteHost
$tray.ContextMenuStrip = [Windows.Forms.ContextMenuStrip]::new()
$status = $tray.ContextMenuStrip.Items.Add('Aguardando configuração')
$destination = $tray.ContextMenuStrip.Items.Add($siteHost)
$destination.Enabled = $false
$status.Enabled = $false
$versionPath = Join-Path $PSScriptRoot 'agent-version.txt'
$versionText = Get-Content -LiteralPath $versionPath -Raw -ErrorAction SilentlyContinue
$agentVersion = if ($versionText) { $versionText.Trim() }
if ($agentVersion -cmatch '^[0-9]+\.[0-9]+\.[0-9]+$') {
    $versionItem = $tray.ContextMenuStrip.Items.Add("Versão do agente $agentVersion")
    $versionItem.Enabled = $false
}

function Save-TrayDiagnostic([string]$Stage, [string]$Token = '') {
    try {
        if (!$Token -and $script:settings.token) {
            $Token = [Net.NetworkCredential]::new('', (ConvertTo-SecureString $script:settings.token)).Password
        }
        $queue = Get-ChatFC27DiagnosticQueue ([Uri]$siteUrl) $Token
        Add-ChatFC27Diagnostic $queue $Stage 'agent_error' $agentVersion
    } catch {
        # The tray must still display the original failure.
    }
}
$openSite = $tray.ContextMenuStrip.Items.Add('Abrir ChatFC27')
$syncNow = $tray.ContextMenuStrip.Items.Add('Sincronizar agora')
$settingsMenu = $tray.ContextMenuStrip.Items.Add('Trocar carreira ou configurar…')
$quit = $tray.ContextMenuStrip.Items.Add('Sair')
$tray.Visible = $true
$tray.BalloonTipTitle = 'ChatFC27 Agente Ativo'
$tray.BalloonTipText = 'O agente está rodando na bandeja do sistema (clique na seta ^ se estiver oculto).'
try { $tray.ShowBalloonTip(4000) } catch {}

function Get-DetectedCareers {
    param([string]$Codec)
    $list = @()
    $seen = @{}
    $settingsDir = Join-Path $env:LOCALAPPDATA 'EA SPORTS FC 27\settings'
    $candidates = @()
    if (Test-Path -LiteralPath $settingsDir) {
        $candidates += @(Get-ChildItem -LiteralPath $settingsDir -Filter 'CmMgr*' -File -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending)
    }
    if ($script:settings -and $script:settings.save -and (Test-Path -LiteralPath $script:settings.save -PathType Leaf)) {
        if ($candidates.FullName -notcontains $script:settings.save) {
            $candidates += (Get-Item -LiteralPath $script:settings.save)
        }
    }
    foreach ($file in $candidates) {
        if ($seen[$file.FullName]) { continue }
        $seen[$file.FullName] = $true
        try {
            $raw = & $Codec snapshot $file.FullName 2>$null
            if ($raw) {
                $snap = $raw | ConvertFrom-Json
                if ($snap.club -and $snap.club.name) {
                    $league = if ($snap.standing -and $snap.standing.league_name) { [string]$snap.standing.league_name } else { '' }
                    $list += [pscustomobject]@{
                        Path = $file.FullName
                        FileName = $file.Name
                        ClubName = [string]$snap.club.name
                        ClubId = [string]$snap.club.id
                        League = $league
                        Modified = $file.LastWriteTime
                        Career = [string]$snap.career
                    }
                }
            }
        } catch {}
    }
    return $list
}

function Get-CareerSelectionBinding($Previous, $Chosen, [bool]$SameAccount, [string]$SelectedUid) {
    if ($SelectedUid -cnotmatch '^[a-f0-9]{31}$') { $SelectedUid = $null }
    $known = @{}
    if ($SameAccount) {
        foreach ($entry in $Previous.careerBindings.PSObject.Properties) {
            $known[$entry.Name] = [string]$entry.Value
        }
        if ($Previous.saveUid -and $Previous.career -and $Previous.careerClub) {
            $known["$($Previous.saveUid):$($Previous.careerClub)"] = $Previous.career
        }
    }

    $career = $null
    if ($SelectedUid) {
        $key = "${SelectedUid}:$($Chosen.ClubId)"
        $career = $known[$key]
        if (!$career -and $SameAccount -and !$Previous.saveUid -and
            $Chosen.Path -ieq $Previous.save -and $Previous.careerClub -eq $Chosen.ClubId) {
            $career = $Previous.career
        }
        if (!$career) {
            # The codec's fallback uses the path and club, which a replacement save can reuse.
            $identity = [Text.Encoding]::UTF8.GetBytes("chatfc27-save:$key")
            $hash = [Security.Cryptography.SHA256]::Create()
            try { $career = [BitConverter]::ToString($hash.ComputeHash($identity)).Replace('-', '').ToLowerInvariant() }
            finally { $hash.Dispose() }
        }
        $known[$key] = $career
    } elseif ($SameAccount -and !$Previous.saveUid -and
        $Chosen.Path -ieq $Previous.save -and $Previous.careerClub -eq $Chosen.ClubId) {
        $career = $Previous.career
    }

    [pscustomobject]@{
        career = $career
        careerClub = $(if ($career) { $Chosen.ClubId })
        saveUid = $SelectedUid
        careerBindings = $known
        kept = $SameAccount -and $career -and $career -ceq $Previous.career
    }
}

function Show-SetupWizard {
    param([switch]$ForceFull, [switch]$AutoConnect)

    $originalToken = if ($script:settings -and $script:settings.token) {
        try { [Net.NetworkCredential]::new('', (ConvertTo-SecureString $script:settings.token)).Password } catch { '' }
    } else { '' }
    $wizard = [pscustomobject]@{
        Token = $originalToken
        LinkStep = $(if ($ForceFull -or !$originalToken) { 'Account' })
        LinkError = ''
        BrowserLinked = [bool]$script:settings.firstSyncPending
        Careers = @(Get-DetectedCareers $codec)
        ApplyChanges = $(if ($script:settings -and $null -ne $script:settings.applyChanges) { [bool]$script:settings.applyChanges } else { $true })
        LiveEditor = $(if ($script:settings -and $null -ne $script:settings.liveEditorScript) { [bool]$script:settings.liveEditorScript } else { $true })
        Selected = 0
        Attempt = $null
        Worker = $null
        Task = $null
    }
    $linkTimer = [Windows.Forms.Timer]::new()
    $linkTimer.Interval = 200
    if ($script:settings -and $script:settings.save) {
        for ($i = 0; $i -lt $wizard.Careers.Count; $i++) {
            if ($wizard.Careers[$i].Path -ieq $script:settings.save) {
                $wizard.Selected = $i
                break
            }
        }
    }

    $dialog = [Windows.Forms.Form]::new()
    $dialog.Text = 'ChatFC27 - Conectar ao Jogo'
    $dialog.StartPosition = 'CenterScreen'
    $dialog.FormBorderStyle = 'FixedDialog'
    $dialog.MaximizeBox = $false
    $dialog.MinimizeBox = $false
    $dialog.ClientSize = [Drawing.Size]::new(560, 460)
    $dialog.BackColor = [Drawing.Color]::White

    $header = [Windows.Forms.Panel]::new()
    $header.Dock = [Windows.Forms.DockStyle]::Top
    $header.Height = 72
    $header.BackColor = [Drawing.Color]::FromArgb(23, 26, 34)

    $lblLogo = [Windows.Forms.Label]::new()
    $lblLogo.Text = 'ChatFC27'
    $lblLogo.Font = [Drawing.Font]::new('Segoe UI', 15, [Drawing.FontStyle]::Bold)
    $lblLogo.ForeColor = [Drawing.Color]::White
    $lblLogo.Location = [Drawing.Point]::new(20, 14)
    $lblLogo.AutoSize = $true

    $lblStep = [Windows.Forms.Label]::new()
    $lblStep.Font = [Drawing.Font]::new('Segoe UI', 9.5)
    $lblStep.ForeColor = [Drawing.Color]::FromArgb(157, 168, 185)
    $lblStep.Location = [Drawing.Point]::new(22, 42)
    $lblStep.AutoSize = $true
    $header.Controls.AddRange(@($lblLogo, $lblStep))

    $footer = [Windows.Forms.Panel]::new()
    $footer.Dock = [Windows.Forms.DockStyle]::Bottom
    $footer.Height = 58
    $footer.BackColor = [Drawing.Color]::FromArgb(245, 246, 248)

    $btnCancel = [Windows.Forms.Button]::new()
    $btnCancel.Text = 'Cancelar'
    $btnCancel.SetBounds(20, 14, 85, 30)
    $btnCancel.Font = [Drawing.Font]::new('Segoe UI', 9)
    $btnCancel.Add_Click({ $dialog.Close() })

    $btnBack = [Windows.Forms.Button]::new()
    $btnBack.Text = '← Voltar'
    $btnBack.SetBounds(253, 14, 90, 30)
    $btnBack.Font = [Drawing.Font]::new('Segoe UI', 9)

    $btnNext = [Windows.Forms.Button]::new()
    $btnNext.Text = 'Avançar →'
    $btnNext.SetBounds(353, 14, 187, 30)
    $btnNext.Font = [Drawing.Font]::new('Segoe UI', 9, [Drawing.FontStyle]::Bold)
    $btnNext.BackColor = [Drawing.Color]::FromArgb(44, 98, 246)
    $btnNext.ForeColor = [Drawing.Color]::White
    $btnNext.FlatStyle = [Windows.Forms.FlatStyle]::Flat
    $btnNext.FlatAppearance.BorderSize = 0

    $footer.Controls.AddRange(@($btnCancel, $btnBack, $btnNext))

    $body = [Windows.Forms.Panel]::new()
    $body.Dock = [Windows.Forms.DockStyle]::Fill
    $body.BackColor = [Drawing.Color]::White

    $dialog.Controls.AddRange(@($body, $footer, $header))

    $script:steps = @()
    function Refresh-StepList {
        $script:steps = @()
        if ($wizard.LinkStep) { $script:steps += $wizard.LinkStep }
        $script:steps += @('Career', 'Confirm')
    }
    Refresh-StepList

    $script:currentIdx = 0

    function Render-Step {
        $body.Controls.Clear()
        $stepName = $script:steps[$script:currentIdx]
        $total = $script:steps.Count
        $pos = $script:currentIdx + 1

        $btnBack.Visible = ($script:currentIdx -gt 0)
        $btnNext.Enabled = $true
        $isFinal = ($script:currentIdx -eq ($total - 1))
        if ($isFinal) {
            $btnNext.Text = 'Sincronizar carreira'
            $btnNext.BackColor = [Drawing.Color]::FromArgb(24, 74, 55)
        } else {
            $btnNext.Text = 'Avançar →'
            $btnNext.BackColor = [Drawing.Color]::FromArgb(44, 98, 246)
        }

        switch ($stepName) {
            'Account' {
                $lblStep.Text = 'Vínculo com o computador'
                $btnNext.Text = if ($wizard.Worker) { 'Aguardando confirmação…' } elseif ($wizard.LinkError) { 'Tentar novamente' } else { 'Conectar minha conta' }
                $btnNext.BackColor = [Drawing.Color]::FromArgb(24, 74, 55)
                $btnNext.Enabled = !$wizard.Worker

                $title = [Windows.Forms.Label]::new()
                $title.Text = 'Conecte sua conta do ChatFC27'
                $title.Font = [Drawing.Font]::new('Segoe UI', 14, [Drawing.FontStyle]::Bold)
                $title.SetBounds(24, 18, 512, 33)

                $description = [Windows.Forms.Label]::new()
                $description.Text = if ($wizard.Worker) { 'Confirme o vínculo na página do ChatFC27 que foi aberta no seu navegador.' }
                                    else { 'O navegador abre o ChatFC27 para você confirmar o vínculo com este computador.' }
                $description.Font = [Drawing.Font]::new('Segoe UI', 10)
                $description.SetBounds(24, 59, 512, 48)
                $body.Controls.AddRange(@($title, $description))

                if ($wizard.LinkError) {
                    $errorLabel = [Windows.Forms.Label]::new()
                    $errorLabel.Text = $wizard.LinkError
                    $errorLabel.ForeColor = [Drawing.Color]::FromArgb(140, 37, 54)
                    $errorLabel.Font = [Drawing.Font]::new('Segoe UI', 10)
                    $errorLabel.SetBounds(24, 112, 512, 54)
                    $body.Controls.Add($errorLabel)
                }

                $manual = [Windows.Forms.LinkLabel]::new()
                $manual.Text = 'Usar código de vínculo'
                $manual.AutoSize = $true
                $manual.Location = [Drawing.Point]::new(24, 216)
                $manual.Enabled = !$wizard.Worker
                $manual.Add_LinkClicked({
                    $wizard.LinkStep = 'Token'
                    Refresh-StepList
                    Render-Step
                })
                $body.Controls.Add($manual)

                if ($wizard.Token) {
                    $continue = [Windows.Forms.LinkLabel]::new()
                    $continue.Text = 'Continuar com a conexão atual'
                    $continue.AutoSize = $true
                    $continue.Location = [Drawing.Point]::new(24, 184)
                    $continue.Enabled = !$wizard.Worker
                    $continue.Add_LinkClicked({
                        $wizard.LinkStep = $null
                        Refresh-StepList
                        Render-Step
                    })
                    $body.Controls.Add($continue)
                }
            }

            'Career' {
                $lblStep.Text = "Passo ${pos} de ${total} - Escolha sua carreira"

                $lblT = [Windows.Forms.Label]::new()
                $lblT.Text = 'Qual carreira você quer conectar?'
                $lblT.Font = [Drawing.Font]::new('Segoe UI', 12, [Drawing.FontStyle]::Bold)
                $lblT.ForeColor = [Drawing.Color]::FromArgb(17, 24, 39)
                $lblT.SetBounds(24, 16, 512, 28)

                $lblSub = [Windows.Forms.Label]::new()
                $lblSub.Text = 'Detectamos suas carreiras do EA SPORTS FC 27. Escolha o seu clube:'
                $lblSub.Font = [Drawing.Font]::new('Segoe UI', 9)
                $lblSub.ForeColor = [Drawing.Color]::FromArgb(75, 85, 99)
                $lblSub.SetBounds(24, 46, 512, 34)

                $body.Controls.AddRange(@($lblT, $lblSub))

                if ($wizard.Careers.Count -gt 0) {
                    $lst = [Windows.Forms.ListBox]::new()
                    $lst.SetBounds(24, 85, 512, 185)
                    $lst.DrawMode = [Windows.Forms.DrawMode]::OwnerDrawFixed
                    $lst.ItemHeight = 54
                    $lst.BorderStyle = [Windows.Forms.BorderStyle]::FixedSingle
                    $lst.Font = [Drawing.Font]::new('Segoe UI', 9.5)
                    $lst.IntegralHeight = $false

                    for ($i = 0; $i -lt $wizard.Careers.Count; $i++) { [void]$lst.Items.Add($i) }
                    $lst.SelectedIndex = [Math]::Min($wizard.Selected, ($wizard.Careers.Count - 1))

                    $lst.Add_DrawItem({
                        param($s, $e)
                        if ($e.Index -lt 0 -or $e.Index -ge $wizard.Careers.Count) { return }
                        $item = $wizard.Careers[$e.Index]
                        $sel = ($e.State -band [Windows.Forms.DrawItemState]::Selected) -ne 0
                        $bg = if ($sel) { [Drawing.Color]::FromArgb(235, 242, 254) } else { [Drawing.Color]::White }
                        $b = [Drawing.SolidBrush]::new($bg)
                        $e.Graphics.FillRectangle($b, $e.Bounds)
                        $b.Dispose()

                        if ($sel) {
                            $pen = [Drawing.Pen]::new([Drawing.Color]::FromArgb(44, 98, 246), 1.5)
                            $e.Graphics.DrawRectangle($pen, $e.Bounds.X + 1, $e.Bounds.Y + 1, $e.Bounds.Width - 2, $e.Bounds.Height - 2)
                            $pen.Dispose()
                        }

                        $tf = [Drawing.Font]::new('Segoe UI', 10.5, [Drawing.FontStyle]::Bold)
                        $tc = if ($sel) { [Drawing.Color]::FromArgb(29, 78, 216) } else { [Drawing.Color]::FromArgb(17, 24, 39) }
                        $tb = [Drawing.SolidBrush]::new($tc)
                        $e.Graphics.DrawString(('⚽  ' + $item.ClubName), $tf, $tb, ($e.Bounds.X + 12), ($e.Bounds.Y + 6))
                        $tf.Dispose(); $tb.Dispose()

                        $sf = [Drawing.Font]::new('Segoe UI', 8.5)
                        $sb = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(107, 114, 128))
                        $dateStr = $item.Modified.ToString('dd/MM/yyyy HH:mm')
                        $subMsg = if ($item.League) { "$($item.League)  ·  Salvo em: $dateStr" } else { "Salvo em: $dateStr" }
                        $e.Graphics.DrawString($subMsg, $sf, $sb, ($e.Bounds.X + 14), ($e.Bounds.Y + 28))
                        $sf.Dispose(); $sb.Dispose()
                    })

                    $lst.Add_SelectedIndexChanged({
                        param($sender)
                        if ($sender.SelectedIndex -ge 0) { $wizard.Selected = $sender.SelectedIndex }
                    })
                    $lst.Add_DoubleClick({
                        param($sender)
                        if ($sender.SelectedIndex -ge 0) { $btnNext.PerformClick() }
                    })

                    $btnBrowse = [Windows.Forms.Button]::new()
                    $btnBrowse.Text = '📁 Procurar outro arquivo de save…'
                    $btnBrowse.SetBounds(24, 278, 250, 30)
                    $btnBrowse.Font = [Drawing.Font]::new('Segoe UI', 8.5)
                    $btnBrowse.FlatStyle = [Windows.Forms.FlatStyle]::Flat
                    $btnBrowse.FlatAppearance.BorderColor = [Drawing.Color]::FromArgb(209, 213, 219)
                    $btnBrowse.Add_Click({
                        $picker = [Windows.Forms.OpenFileDialog]::new()
                        try {
                            $picker.InitialDirectory = Join-Path $env:LOCALAPPDATA 'EA SPORTS FC 27\settings'
                            $picker.Filter = 'Carreira de técnico (CmMgr*)|CmMgr*|Todos os arquivos|*.*'
                            if ($picker.ShowDialog($dialog) -eq 'OK') {
                                try {
                                    $raw = & $codec snapshot $picker.FileName 2>$null
                                    $snap = if ($raw) { $raw | ConvertFrom-Json } else { $null }
                                    $cName = if ($snap.club -and $snap.club.name) { [string]$snap.club.name } else { [IO.Path]::GetFileNameWithoutExtension($picker.FileName) }
                                    $cLeague = if ($snap.standing -and $snap.standing.league_name) { [string]$snap.standing.league_name } else { 'Arquivo personalizado' }
                                    $entry = [pscustomobject]@{
                                        Path = $picker.FileName
                                        FileName = [IO.Path]::GetFileName($picker.FileName)
                                        ClubName = $cName
                                        ClubId = if ($snap.club) { [string]$snap.club.id } else { '' }
                                        League = $cLeague
                                        Modified = (Get-Item -LiteralPath $picker.FileName).LastWriteTime
                                        Career = if ($snap) { [string]$snap.career } else { '' }
                                    }
                                    $wizard.Careers = @($entry) + $wizard.Careers
                                    $wizard.Selected = 0
                                    Render-Step
                                } catch {
                                    [void][Windows.Forms.MessageBox]::Show($dialog, 'Não foi possível ler este arquivo de save.', 'ChatFC27')
                                }
                            }
                        } finally { $picker.Dispose() }
                    })

                    $body.Controls.AddRange(@($lst, $btnBrowse))
                } else {
                    $lblE = [Windows.Forms.Label]::new()
                    $lblE.SetBounds(24, 90, 512, 110)
                    $lblE.Font = [Drawing.Font]::new('Segoe UI', 9.5)
                    $lblE.ForeColor = [Drawing.Color]::FromArgb(75, 85, 99)
                    $lblE.TextAlign = [Drawing.ContentAlignment]::MiddleCenter
                    $lblE.Text = "⚽ Nenhum save de carreira de técnico do FC 27 encontrado na pasta padrão.`n`nAbra o EA SPORTS FC 27 e salve sua carreira de técnico no jogo."

                    $btnRef = [Windows.Forms.Button]::new()
                    $btnRef.Text = '🔄 Verificar novamente'
                    $btnRef.SetBounds(130, 210, 150, 32)
                    $btnRef.Font = [Drawing.Font]::new('Segoe UI', 9)
                    $btnRef.Add_Click({
                        $wizard.Careers = @(Get-DetectedCareers $codec)
                        Render-Step
                    })

                    $btnMan = [Windows.Forms.Button]::new()
                    $btnMan.Text = '📁 Escolher arquivo…'
                    $btnMan.SetBounds(290, 210, 150, 32)
                    $btnMan.Font = [Drawing.Font]::new('Segoe UI', 9)
                    $btnMan.Add_Click({
                        $picker = [Windows.Forms.OpenFileDialog]::new()
                        try {
                            $picker.InitialDirectory = Join-Path $env:LOCALAPPDATA 'EA SPORTS FC 27\settings'
                            $picker.Filter = 'Carreira de técnico (CmMgr*)|CmMgr*|Todos os arquivos|*.*'
                            if ($picker.ShowDialog($dialog) -eq 'OK') {
                                try {
                                    $raw = & $codec snapshot $picker.FileName 2>$null
                                    $snap = if ($raw) { $raw | ConvertFrom-Json } else { $null }
                                    $cName = if ($snap.club -and $snap.club.name) { [string]$snap.club.name } else { [IO.Path]::GetFileNameWithoutExtension($picker.FileName) }
                                    $cLeague = if ($snap.standing -and $snap.standing.league_name) { [string]$snap.standing.league_name } else { 'Arquivo personalizado' }
                                    $wizard.Careers = @([pscustomobject]@{
                                        Path = $picker.FileName
                                        FileName = [IO.Path]::GetFileName($picker.FileName)
                                        ClubName = $cName
                                        ClubId = if ($snap.club) { [string]$snap.club.id } else { '' }
                                        League = $cLeague
                                        Modified = (Get-Item -LiteralPath $picker.FileName).LastWriteTime
                                        Career = if ($snap) { [string]$snap.career } else { '' }
                                    })
                                    $wizard.Selected = 0
                                    Render-Step
                                } catch {}
                            }
                        } finally { $picker.Dispose() }
                    })

                    $body.Controls.AddRange(@($lblE, $btnRef, $btnMan))
                }
            }

            'Token' {
                $lblStep.Text = "Passo ${pos} de ${total} - Código de autenticação"

                $lblT = [Windows.Forms.Label]::new()
                $lblT.Text = 'Código de conexão do Agente (Token)'
                $lblT.Font = [Drawing.Font]::new('Segoe UI', 12, [Drawing.FontStyle]::Bold)
                $lblT.ForeColor = [Drawing.Color]::FromArgb(17, 24, 39)
                $lblT.SetBounds(24, 16, 512, 28)

                $lblSub = [Windows.Forms.Label]::new()
                $lblSub.Text = 'Em Minha conta no site do ChatFC27, abra Usar código de vínculo e copie o código gerado.'
                $lblSub.Font = [Drawing.Font]::new('Segoe UI', 9)
                $lblSub.ForeColor = [Drawing.Color]::FromArgb(75, 85, 99)
                $lblSub.SetBounds(24, 46, 512, 34)

                $script:txtToken = [Windows.Forms.TextBox]::new()
                $script:txtToken.SetBounds(24, 95, 512, 26)
                $script:txtToken.Font = [Drawing.Font]::new('Consolas', 9.5)
                $script:txtToken.Text = $wizard.Token
                $script:txtToken.UseSystemPasswordChar = $true

                $btnPaste = [Windows.Forms.Button]::new()
                $btnPaste.Text = '📋 Colar da área de transferência'
                $btnPaste.SetBounds(24, 130, 240, 30)
                $btnPaste.Font = [Drawing.Font]::new('Segoe UI', 8.5)
                $btnPaste.FlatStyle = [Windows.Forms.FlatStyle]::Flat
                $btnPaste.FlatAppearance.BorderColor = [Drawing.Color]::FromArgb(209, 213, 219)
                $btnPaste.Add_Click({
                    try {
                        $clip = [Windows.Forms.Clipboard]::GetText().Trim()
                        if ($clip) { $script:txtToken.Text = $clip }
                    } catch {}
                })

                $browserLink = [Windows.Forms.LinkLabel]::new()
                $browserLink.Text = 'Conectar pelo navegador'
                $browserLink.AutoSize = $true
                $browserLink.Location = [Drawing.Point]::new(24, 180)
                $browserLink.Add_LinkClicked({
                    $wizard.LinkStep = 'Account'
                    Refresh-StepList
                    Render-Step
                })
                $body.Controls.AddRange(@($lblT, $lblSub, $script:txtToken, $btnPaste, $browserLink))
            }

            'Confirm' {
                $lblStep.Text = "Passo ${pos} de ${total} - Tudo pronto para entrar em campo"

                $lblT = [Windows.Forms.Label]::new()
                $lblT.Text = 'Pronto para conectar ao jogo!'
                $lblT.Font = [Drawing.Font]::new('Segoe UI', 12, [Drawing.FontStyle]::Bold)
                $lblT.ForeColor = [Drawing.Color]::FromArgb(17, 24, 39)
                $lblT.SetBounds(24, 16, 512, 28)

                $lblSub = [Windows.Forms.Label]::new()
                $lblSub.Text = 'Confira os dados da sua conexão e inicie o agente da bandeja:'
                $lblSub.Font = [Drawing.Font]::new('Segoe UI', 9)
                $lblSub.ForeColor = [Drawing.Color]::FromArgb(75, 85, 99)
                $lblSub.SetBounds(24, 46, 512, 34)

                $pnl = [Windows.Forms.Panel]::new()
                $pnl.SetBounds(24, 85, 512, 158)
                $pnl.BackColor = [Drawing.Color]::FromArgb(249, 250, 251)
                $pnl.BorderStyle = [Windows.Forms.BorderStyle]::FixedSingle

                $curCareer = if ($wizard.Selected -ge 0 -and $wizard.Selected -lt $wizard.Careers.Count) {
                    $wizard.Careers[$wizard.Selected]
                } else { $null }

                $cName = if ($curCareer) { $curCareer.ClubName } else { 'Não selecionado' }
                $cLeague = if ($curCareer -and $curCareer.League) { $curCareer.League } else { 'Modo Carreira' }
                $cFile = if ($curCareer) { $curCareer.FileName } else { '' }

                $lClub = [Windows.Forms.Label]::new()
                $lClub.Text = "⚽  Clube: $cName"
                $lClub.Font = [Drawing.Font]::new('Segoe UI', 11, [Drawing.FontStyle]::Bold)
                $lClub.ForeColor = [Drawing.Color]::FromArgb(17, 24, 39)
                $lClub.SetBounds(16, 14, 470, 24)

                $lLeag = [Windows.Forms.Label]::new()
                $lLeag.Text = "🏆  Competição: $cLeague"
                $lLeag.Font = [Drawing.Font]::new('Segoe UI', 9)
                $lLeag.ForeColor = [Drawing.Color]::FromArgb(75, 85, 99)
                $lLeag.SetBounds(16, 42, 470, 20)

                $lSave = [Windows.Forms.Label]::new()
                $lSave.Text = "📁  Arquivo do Save: $cFile"
                $lSave.Font = [Drawing.Font]::new('Segoe UI', 8.5)
                $lSave.ForeColor = [Drawing.Color]::FromArgb(107, 114, 128)
                $lSave.SetBounds(16, 70, 470, 20)

                $lDest = [Windows.Forms.Label]::new()
                $lDest.Text = "🌐  Destino: $siteUrl"
                $lDest.Font = [Drawing.Font]::new('Segoe UI', 8.5)
                $lDest.ForeColor = [Drawing.Color]::FromArgb(107, 114, 128)
                $lDest.SetBounds(16, 94, 470, 20)

                $lStat = [Windows.Forms.Label]::new()
                $lStat.Text = "✓ Sincronização automática em segundo plano a cada salvamento"
                $lStat.Font = [Drawing.Font]::new('Segoe UI', 9, [Drawing.FontStyle]::Bold)
                $lStat.ForeColor = [Drawing.Color]::FromArgb(22, 163, 74)
                $lStat.SetBounds(16, 128, 470, 22)

                $pnl.Controls.AddRange(@($lClub, $lLeag, $lSave, $lDest, $lStat))

                $linkAdv = [Windows.Forms.LinkLabel]::new()
                $linkAdv.Text = 'Configurar conexão da conta…'
                $chkApply = [Windows.Forms.CheckBox]::new()
                $chkApply.Text = 'Aplicar no save as consequências das conversas (OVR, moral, demissão), com backup'
                $chkApply.Font = [Drawing.Font]::new('Segoe UI', 8.5)
                $chkApply.SetBounds(24, 250, 512, 22)
                $chkApply.Checked = $wizard.ApplyChanges
                $chkApply.Add_CheckedChanged({ $wizard.ApplyChanges = $this.Checked })

                $chkLive = [Windows.Forms.CheckBox]::new()
                $chkLive.Text = 'Instalar o script do ChatFC27 na pasta autorun do Live Editor, se existir'
                $chkLive.Font = [Drawing.Font]::new('Segoe UI', 8.5)
                $chkLive.SetBounds(24, 274, 512, 22)
                $chkLive.Checked = $wizard.LiveEditor
                $chkLive.Add_CheckedChanged({ $wizard.LiveEditor = $this.Checked })

                $linkAdv.SetBounds(24, 304, 300, 20)
                $linkAdv.Font = [Drawing.Font]::new('Segoe UI', 8.5)
                $linkAdv.Add_Click({
                    $wizard.LinkStep = 'Account'
                    Refresh-StepList
                    $script:currentIdx = 0
                    Render-Step
                })

                $body.Controls.AddRange(@($lblT, $lblSub, $pnl, $chkApply, $chkLive, $linkAdv))
            }
        }
    }

    $btnBack.Add_Click({
        if ($script:currentIdx -gt 0) {
            $script:currentIdx--
            Render-Step
        }
    })

    function Stop-BrowserLink {
        $linkTimer.Stop()
        if ($wizard.Attempt) { $wizard.Attempt.Listener.Stop() }
        if ($wizard.Worker) { $wizard.Worker.Dispose() }
        $wizard.Attempt = $wizard.Worker = $wizard.Task = $null
    }

    $linkTimer.Add_Tick({
        if (!$wizard.Task -or !$wizard.Task.IsCompleted) { return }
        try {
            $result = $wizard.Worker.EndInvoke($wizard.Task) | Select-Object -First 1
            if ($result.Token) {
                $wizard.Token = $result.Token
                $wizard.BrowserLinked = $true
                if (!$originalToken) {
                    # A user who closes setup before selecting a career can resume with this device link.
                    $pending = [pscustomobject]@{
                        site = $siteUrl
                        token = ConvertFrom-SecureString -SecureString (ConvertTo-SecureString $wizard.Token -AsPlainText -Force)
                        save = $null
                        firstSyncPending = $true
                    }
                    Write-SettingsAtomic $pending
                    $script:settings = $pending
                }
                $wizard.LinkStep = $null
                $script:currentIdx = 0
                Refresh-StepList
            } else {
                $wizard.LinkError = switch ($result.Error) {
                    'link_timeout' { 'O tempo de confirmação acabou. Clique em Tentar novamente para abrir um novo vínculo.' }
                    'device_trial_used' { 'Este Windows já usa o plano grátis em outra conta. Entre no ChatFC27 com essa conta.' }
                    'device_required' { 'Não foi possível identificar este Windows. Abra novamente o aplicativo no PC onde o jogo está instalado.' }
                    'subscription_required' { 'Seu acesso expirou. Consulte a assinatura no site do ChatFC27.' }
                    'agent_limit' { 'Desvincule um computador em Minha conta no site e tente novamente.' }
                    default { 'O vínculo não foi concluído. Confira sua conexão e tente novamente.' }
                }
            }
        } catch {
            Save-TrayDiagnostic 'setup' $wizard.Token
            $wizard.LinkError = 'Não foi possível concluir a configuração neste PC. Tente novamente.'
        } finally {
            Stop-BrowserLink
            Render-Step
            $dialog.Activate()
        }
    })

    $btnNext.Add_Click({
        $curStep = $script:steps[$script:currentIdx]

        if ($curStep -eq 'Account') {
            if ($wizard.Worker) { return }
            $wizard.LinkError = ''
            try {
                $wizard.Attempt = New-ChatFC27BrowserLink ([Uri]$siteUrl)
                $wizard.Worker = [PowerShell]::Create()
                $workerScript = {
                    param($Site, $Attempt, $ModuleDirectory)
                    $ErrorActionPreference = 'Stop'
                    . (Join-Path $ModuleDirectory 'BrowserLink.ps1')
                    Wait-ChatFC27BrowserLink $Site $Attempt $ModuleDirectory
                }
                [void]$wizard.Worker.AddScript($workerScript.ToString()).AddArgument([Uri]$siteUrl).
                    AddArgument($wizard.Attempt).AddArgument($PSScriptRoot)
                $wizard.Task = $wizard.Worker.BeginInvoke()
                Start-Process -FilePath $wizard.Attempt.Url
                $linkTimer.Start()
            } catch {
                Stop-BrowserLink
                Save-TrayDiagnostic 'setup' $wizard.Token
                $wizard.LinkError = 'Não foi possível abrir o navegador. Confira o navegador padrão do Windows e tente novamente.'
            }
            Render-Step
            return
        }

        if ($curStep -eq 'Career') {
            if ($wizard.Selected -lt 0 -or $wizard.Selected -ge $wizard.Careers.Count) {
                [void][Windows.Forms.MessageBox]::Show($dialog, 'Selecione uma carreira para continuar.', 'ChatFC27')
                return
            }
            $script:currentIdx++
            Render-Step
            return
        }

        if ($curStep -eq 'Token') {
            $tText = if ($script:txtToken) { $script:txtToken.Text.Trim() } else { $wizard.Token }
            if ($tText -and $tText -cnotmatch '^[a-f0-9]{64}$') {
                [void][Windows.Forms.MessageBox]::Show($dialog, 'O token deve conter 64 caracteres hexadecimais.', 'ChatFC27')
                return
            }
            if (!$tText -and !$wizard.Token) {
                [void][Windows.Forms.MessageBox]::Show($dialog, 'Informe o código de vínculo da sua conta.', 'ChatFC27')
                return
            }
            if ($tText -and $tText -cne $wizard.Token) {
                $wizard.Token = $tText
                $wizard.BrowserLinked = $false
            }
            $script:currentIdx++
            Render-Step
            return
        }

        if ($curStep -eq 'Confirm') {
            $chosen = if ($wizard.Selected -ge 0 -and $wizard.Selected -lt $wizard.Careers.Count) {
                $wizard.Careers[$wizard.Selected]
            } else { $null }

            if (!$chosen -or !(Test-Path -LiteralPath $chosen.Path -PathType Leaf)) {
                [void][Windows.Forms.MessageBox]::Show($dialog, 'O arquivo da carreira selecionada não foi encontrado.', 'ChatFC27')
                return
            }

            try {
                $encryptedToken = if ($wizard.Token) {
                    ConvertFrom-SecureString -SecureString (ConvertTo-SecureString $wizard.Token -AsPlainText -Force)
                } else { $script:settings.token }

                $selectedUid = $null
                try {
                    $selectedUid = (& $codec live-context $chosen.Path 2>$null | ConvertFrom-Json).save_uid
                } catch {
                    # Older saves may sync without a live identifier.
                }
                $binding = Get-CareerSelectionBinding $script:settings $chosen ($wizard.Token -ceq $originalToken) $selectedUid

                $next = [pscustomobject]@{
                    site = $siteUrl
                    token = $encryptedToken
                    save = $chosen.Path
                    team = $chosen.ClubId
                    career = $binding.career
                    careerClub = $binding.careerClub
                    saveUid = $binding.saveUid
                    careerBindings = $binding.careerBindings
                    firstSyncPending = $wizard.BrowserLinked -or !$binding.kept
                    applyChanges = [bool]$wizard.ApplyChanges
                    liveEditorScript = [bool]$wizard.LiveEditor
                }
                Write-SettingsAtomic $next
                $script:settings = $next
                $script:cache = $null
                $dialog.DialogResult = 'OK'
                $dialog.Close()
            } catch {
                [void][Windows.Forms.MessageBox]::Show($dialog, 'Não foi possível salvar a configuração.', 'ChatFC27')
            }
        }
    })

    Render-Step
    if ($wizard.LinkStep -eq 'Account' -and ($AutoConnect -or (!$ForceFull -and !$originalToken))) {
        $dialog.Add_Shown({ $btnNext.PerformClick() })
    }
    try { return $dialog.ShowDialog() } finally {
        Stop-BrowserLink
        $linkTimer.Dispose()
        $dialog.Dispose()
    }
}

function Edit-Settings {
    return Show-SetupWizard -ForceFull
}

function Show-CareerReady {
    $ready = [Windows.Forms.Form]::new()
    $ready.Text = 'ChatFC27'
    $ready.ClientSize = [Drawing.Size]::new(435, 160)
    $ready.StartPosition = 'CenterScreen'
    $ready.FormBorderStyle = 'FixedDialog'
    $ready.MaximizeBox = $false
    $ready.MinimizeBox = $false
    $ready.BackColor = [Drawing.Color]::White

    $title = [Windows.Forms.Label]::new()
    $title.Text = 'Carreira sincronizada'
    $title.Font = [Drawing.Font]::new('Segoe UI', 14, [Drawing.FontStyle]::Bold)
    $title.SetBounds(24, 22, 387, 34)

    $detail = [Windows.Forms.Label]::new()
    $detail.Text = 'Suas conversas já estão disponíveis no ChatFC27.'
    $detail.Font = [Drawing.Font]::new('Segoe UI', 10)
    $detail.SetBounds(24, 61, 387, 24)

    $open = [Windows.Forms.Button]::new()
    $open.Text = 'Abrir minha carreira'
    $open.Font = [Drawing.Font]::new('Segoe UI', 9, [Drawing.FontStyle]::Bold)
    $open.SetBounds(24, 104, 185, 34)
    $open.BackColor = [Drawing.Color]::FromArgb(24, 74, 55)
    $open.ForeColor = [Drawing.Color]::White
    $open.FlatStyle = 'Flat'
    $open.FlatAppearance.BorderSize = 0
    $open.Add_Click({
        param($sender)
        Start-Process -FilePath $siteUrl
        $sender.FindForm().Close()
    })
    $ready.Controls.AddRange(@($title, $detail, $open))
    $ready.AcceptButton = $open
    $ready.Add_FormClosed({ param($sender) $sender.Dispose() })
    $ready.Show()
}

function Start-Sync {
    if (!$script:settings -or $script:job) { return }
    try {
        $token = [Net.NetworkCredential]::new('', (ConvertTo-SecureString $script:settings.token)).Password
        $script:job = [PowerShell]::Create()
        [void]$script:job.AddScript($sync.ToString()).AddArgument($codec).AddArgument($siteUrl).
            AddArgument($script:settings.save).AddArgument($script:settings.team).AddArgument($token).AddArgument($script:cache).
            AddArgument($script:settings.career).AddArgument($script:settings.careerClub).AddArgument($PSScriptRoot).
            AddArgument($SaveOnly.IsPresent).AddArgument($script:settings.saveUid)
        $script:jobResult = $script:job.BeginInvoke()
        if (!$script:cache) { $status.Text = 'Sincronizando…' }
        if (!$script:cache -and $script:settings.firstSyncPending) {
            $tray.BalloonTipIcon = [Windows.Forms.ToolTipIcon]::Info
            $tray.BalloonTipTitle = 'ChatFC27'
            $tray.BalloonTipText = 'Sincronizando a carreira selecionada…'
            $tray.ShowBalloonTip(3000)
        }
        $syncNow.Enabled = $false
        $settingsMenu.Enabled = $false
    } catch {
        Save-TrayDiagnostic 'setup' $token
        if ($script:job) { $script:job.Dispose() }
        $script:job = $null
        $status.Text = 'Não foi possível iniciar a sincronização'
    }
}

$poll = [Windows.Forms.Timer]::new()
$poll.Interval = 300
$poll.Add_Tick({
    if (!$script:jobResult -or !$script:jobResult.IsCompleted) { return }
    try {
        $result = $script:job.EndInvoke($script:jobResult)
        if ($script:job.HadErrors -or !$result.Count) { throw 'Sem confirmação do servidor.' }
        if ($result[0].Error) {
            throw ('A leitura do jogo falhou: ' + $result[0].Error + '. Veja a orientação no webapp.')
        }
        $script:cache = $result[0]
        $dirty = $false
        $next = $script:settings | ConvertTo-Json | ConvertFrom-Json
        $firstSync = $script:settings.firstSyncPending -and $script:cache.Posted
        if ($firstSync) {
            $next.firstSyncPending = $false
            $dirty = $true
        }
        if (!$script:settings.career -or !$script:settings.careerClub) {
            $next | Add-Member -NotePropertyName career -NotePropertyValue $script:cache.Career -Force
            $next | Add-Member -NotePropertyName careerClub -NotePropertyValue $script:cache.ClubId -Force
            $dirty = $true
        }
        if ($script:cache.SavePath -and $script:cache.SavePath -ne $script:settings.save) {
            $next.save = $script:cache.SavePath
            $dirty = $true
        }
        if (!$script:settings.saveUid -and $script:cache.SavePath -and $script:cache.Posted) {
            $context = & $codec live-context $script:cache.SavePath 2>$null | ConvertFrom-Json
            if ($context.save_uid -cmatch '^[a-f0-9]{31}$') {
                $next | Add-Member -NotePropertyName saveUid -NotePropertyValue $context.save_uid -Force
                $dirty = $true
            }
        }
        if ($dirty) {
            Write-SettingsAtomic $next
            $script:settings = $next
        }
        if ($script:cache.Fired) {
            $status.Text = 'Contrato rescindido (Demitido)'
            $tray.BalloonTipIcon = [Windows.Forms.ToolTipIcon]::Error
            $tray.BalloonTipTitle = 'ChatFC27 - DEMISSÃO NO JOGO'
            $tray.BalloonTipText = 'A Diretoria no chat rescindiu o contrato. O save do jogo foi atualizado com a demissão. Recarregue a carreira para ver a rescisão.'
            $tray.ShowBalloonTip(7000)
            try { [System.Media.SystemSounds]::Hand.Play() } catch {}
        } elseif ($script:cache.Posted) {
            $status.Text = if ($script:cache.Source -eq 'live') {
                'Leitura ao vivo enviada às ' + (Get-Date -Format 'HH:mm:ss')
            } elseif ($script:cache.NewSave) {
                'Save sincronizado às ' + (Get-Date -Format 'HH:mm:ss')
            } else {
                'Conectado · aguardando novo save'
            }
            try {
                $convertScript = Join-Path (Split-Path -Parent $PSScriptRoot) 'scripts/convert_heads.py'
                $ddsDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'web/public/heads/dds'
                if ((Test-Path -LiteralPath $ddsDir) -and @(Get-ChildItem -LiteralPath $ddsDir -Filter '*.dds').Count -gt 0) {
                    python $convertScript 2>$null
                }
            } catch {}
        }
        if ($firstSync) { Show-CareerReady }
        $script:lastError = $null
    } catch {
        $status.Text = 'Falha na sincronização'
        $errorCause = if ($script:job.Streams.Error.Count) { $script:job.Streams.Error[0].Exception } else { $_.Exception }
        $detail = $errorCause.GetBaseException().Message
        if ($detail -ceq 'career_mismatch') {
            $detail = 'O save mudou. Use “Trocar carreira ou configurar…” no ícone do ChatFC27 e selecione o arquivo que deseja sincronizar.'
        }
        $tray.BalloonTipTitle = 'ChatFC27'
        $tray.BalloonTipText = $detail.Substring(0, [Math]::Min(220, $detail.Length))
        if ($detail -ne $script:lastError) { $tray.ShowBalloonTip(4500) }
        $script:lastError = $detail
    } finally {
        $script:job.Dispose()
        $script:job = $null
        $script:jobResult = $null
        $syncNow.Enabled = $true
        $settingsMenu.Enabled = $true
    }
})

$saveWatcher = $null
$watchIds = @('ChatFC27.Save.Created', 'ChatFC27.Save.Changed', 'ChatFC27.Save.Renamed')
$saveChangeAt = $null

function Watch-SaveFolder {
    foreach ($sourceId in $watchIds) {
        Unregister-Event -SourceIdentifier $sourceId -ErrorAction SilentlyContinue
        Remove-Event -SourceIdentifier $sourceId -ErrorAction SilentlyContinue
    }
    if ($script:saveWatcher) {
        $script:saveWatcher.Dispose()
        $script:saveWatcher = $null
    }
    $script:saveChangeAt = $null
    if (!$script:settings.save) { return }
    $folder = Split-Path -Parent $script:settings.save
    if (!$folder -or !(Test-Path -LiteralPath $folder -PathType Container)) { return }
    try {
        $script:saveWatcher = [IO.FileSystemWatcher]::new($folder, 'CmMgr*')
        $script:saveWatcher.NotifyFilter = [IO.NotifyFilters]'FileName, LastWrite, Size'
        foreach ($sourceId in $watchIds) {
            $eventName = $sourceId.Substring($sourceId.LastIndexOf('.') + 1)
            Register-ObjectEvent -InputObject $script:saveWatcher -EventName $eventName -SourceIdentifier $sourceId
        }
        $script:saveWatcher.EnableRaisingEvents = $true
    } catch {
        Save-TrayDiagnostic 'watcher'
        if ($script:saveWatcher) { $script:saveWatcher.Dispose() }
        $script:saveWatcher = $null
    }
}

$diskPoll = [Windows.Forms.Timer]::new()
$diskPoll.Interval = 300
$diskPoll.Add_Tick({
    foreach ($sourceId in $watchIds) {
        $events = @(Get-Event -SourceIdentifier $sourceId -ErrorAction SilentlyContinue)
        if ($events.Count) {
            Remove-Event -SourceIdentifier $sourceId -ErrorAction SilentlyContinue
            if ($events | Where-Object { $_.SourceEventArgs.Name -match '^CmMgr[A-Za-z0-9]+$' } | Select-Object -First 1) {
                $script:saveChangeAt = [DateTime]::UtcNow
            }
        }
    }
    if ($script:saveChangeAt -and !$script:job -and $interval.Enabled -and
        ([DateTime]::UtcNow - $script:saveChangeAt).TotalMilliseconds -ge 600) {
        $script:saveChangeAt = $null
        Start-Sync
    }
})

$interval = [Windows.Forms.Timer]::new()
$interval.Interval = 10000
$interval.Add_Tick({ Start-Sync })
$syncNow.Add_Click({ $script:cache = $null; Start-Sync })
$settingsMenu.Add_Click({
    $interval.Stop()
    if ((Show-SetupWizard -ForceFull) -eq 'OK') {
        Watch-SaveFolder
        Start-Sync
    }
    $interval.Start()
})
$openSite.Add_Click({ Start-Process $siteUrl })
$tray.Add_DoubleClick({ $openSite.PerformClick() })
$quit.Add_Click({ [Windows.Forms.Application]::Exit() })

$connectTimer = [Windows.Forms.Timer]::new()
$connectTimer.Interval = 300
$connectTimer.Add_Tick({
    if (!$settingsMenu.Enabled -or !$connectSignal.WaitOne(0)) { return }
    $connectTimer.Stop()
    $interval.Stop()
    try {
        if ((Show-SetupWizard -ForceFull -AutoConnect) -eq 'OK') {
            Watch-SaveFolder
            Start-Sync
        }
    } finally {
        $interval.Start()
        $connectTimer.Start()
    }
})

try {
    $saveFolder = if ($script:settings.save) { Split-Path -Parent $script:settings.save }
    $canRecoverSave = $script:settings.saveUid -cmatch '^[a-f0-9]{31}$' -and $saveFolder -and
        (Test-Path -LiteralPath $saveFolder -PathType Container)
    $hasValidConfig = $script:settings -and $script:settings.token -and
        ($canRecoverSave -or ($script:settings.save -and (Test-Path -LiteralPath $script:settings.save -PathType Leaf)))
    if (!$hasValidConfig -or $ShowConfig -or $ConnectAccount) {
        $result = Show-SetupWizard -ForceFull:($ShowConfig -or $ConnectAccount) -AutoConnect:$ConnectAccount.IsPresent
        if ($result -ne 'OK' -and !$hasValidConfig) { return }
    }
    if (!$SaveOnly -and $script:settings -and $script:settings.liveEditorScript -eq $false) { [void](Remove-ChatFC27LiveAutorun) }
    elseif (!$SaveOnly) { [void](Sync-ChatFC27LiveAutorun -ModuleDirectory $PSScriptRoot) }
    Watch-SaveFolder
    Start-Sync
    $poll.Start()
    $interval.Start()
    $diskPoll.Start()
    $connectTimer.Start()
    [Windows.Forms.Application]::Run()
} finally {
    $connectTimer.Dispose()
    $connectSignal.Dispose()
    $poll.Dispose()
    $interval.Dispose()
    $diskPoll.Dispose()
    foreach ($sourceId in $watchIds) {
        Unregister-Event -SourceIdentifier $sourceId -ErrorAction SilentlyContinue
        Remove-Event -SourceIdentifier $sourceId -ErrorAction SilentlyContinue
    }
    if ($script:saveWatcher) { $script:saveWatcher.Dispose() }
    $tray.Visible = $false
    $tray.Dispose()
    if ($script:job) { $script:job.Dispose() }
    $mutex.ReleaseMutex()
    $mutex.Dispose()
}
