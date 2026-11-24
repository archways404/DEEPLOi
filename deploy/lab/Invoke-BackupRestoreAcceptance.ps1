[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$labRoot = $PSScriptRoot
$envFile = Join-Path $labRoot '.lab.env'
$composeFile = Join-Path $labRoot 'compose.yaml'
$artifactDir = Join-Path $labRoot 'artifacts'
$backupPath = Join-Path $artifactDir 'restore-source.db'
$composeArgs = @('compose', '--project-directory', $labRoot, '--env-file', $envFile, '-f', $composeFile)
$restoreArgs = $composeArgs + @('--profile', 'restore')
$restoreVolume = 'deplj-acceptance_deplj_restore_data'
$username = 'acceptance-owner'
$password = 'acceptance-only correct horse battery staple'
$credential = 'restore-proof credential value 01'
$probeName = "Backup restore probe $([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())"

if (-not (Test-Path -LiteralPath $envFile)) { throw 'Start the disposable lab first.' }
New-Item -ItemType Directory -Force -Path $artifactDir | Out-Null
if (Test-Path -LiteralPath $backupPath) { Remove-Item -LiteralPath $backupPath -Force }

function New-DepljSession([string]$BaseUrl) {
    $loginBody = @{ username = $username; password = $password } | ConvertTo-Json
    $login = Invoke-RestMethod -Method Post -Uri "$BaseUrl/api/auth/login" -ContentType 'application/json' -Body $loginBody -SessionVariable webSession
    return @{ Session = $webSession; Csrf = $login.csrf_token }
}

try {
    $source = New-DepljSession 'http://localhost:8084'
    $integrationBody = @{
        kind = 'nginx_ui'
        name = $probeName
        base_url = 'http://nginx-ui:9000'
        config = @{}
        credential = $credential
    } | ConvertTo-Json -Depth 5
    $integration = Invoke-RestMethod -Method Post -Uri 'http://localhost:8084/api/integrations' -ContentType 'application/json' -Body $integrationBody -WebSession $source.Session -Headers @{ 'x-csrf-token' = $source.Csrf }
    Invoke-WebRequest -Method Post -Uri 'http://localhost:8084/api/backups/database' -WebSession $source.Session -Headers @{ 'x-csrf-token' = $source.Csrf } -OutFile $backupPath

    $bytes = [IO.File]::ReadAllBytes($backupPath)
    if ($bytes.Length -lt 4096 -or [Text.Encoding]::ASCII.GetString($bytes, 0, 15) -ne 'SQLite format 3') {
        throw 'The downloaded control-plane backup is not a valid SQLite database.'
    }
    $backupHash = (Get-FileHash -LiteralPath $backupPath -Algorithm SHA256).Hash.ToLowerInvariant()

    docker @($restoreArgs + @('run', '--rm', '--no-deps', '--entrypoint', 'sh', 'deplj-restore', '-c', 'cp /restore-source/restore-source.db /var/lib/deplj/deplj.db')) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The database snapshot could not be copied into the clean restore volume.' }
    docker @($restoreArgs + @('up', '-d', '--no-deps', 'deplj-restore')) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The clean restore control plane did not start.' }
    $portLine = (docker @($restoreArgs + @('port', 'deplj-restore', '8080'))).Trim()
    if ($LASTEXITCODE -ne 0 -or $portLine -notmatch ':(\d+)$') { throw "The clean restore port could not be resolved: $portLine" }
    $restoreBaseUrl = "http://127.0.0.1:$($Matches[1])"

    $deadline = (Get-Date).AddMinutes(2)
    do {
        Start-Sleep -Seconds 2
        try {
            $ready = Invoke-RestMethod -Uri "$restoreBaseUrl/health/ready"
            $restoreReady = $ready.status -eq 'ready'
        } catch {
            $restoreReady = $false
        }
    } until ($restoreReady -or (Get-Date) -gt $deadline)
    if (-not $restoreReady) { throw 'The clean restore control plane did not become ready.' }

    $restored = New-DepljSession $restoreBaseUrl
    $bootstrap = Invoke-RestMethod -Uri "$restoreBaseUrl/api/bootstrap"
    if (-not $bootstrap.configured) { throw 'The restored owner account is missing.' }
    $integrations = Invoke-RestMethod -Uri "$restoreBaseUrl/api/integrations" -WebSession $restored.Session
    $restoredIntegration = $integrations.items | Where-Object { $_.id -eq $integration.id } | Select-Object -First 1
    if (-not $restoredIntegration) { throw 'The encrypted integration record is missing after restore.' }
    $probe = Invoke-RestMethod -Method Post -Uri "$restoreBaseUrl/api/integrations/$($integration.id)/test" -WebSession $restored.Session -Headers @{ 'x-csrf-token' = $restored.Csrf }
    if ($probe.status -notin @('connected', 'error')) { throw 'The restored credential probe returned an unknown state.' }

    Write-Host ''
    Write-Host 'Clean backup and restore acceptance passed.' -ForegroundColor Green
    Write-Host "Snapshot SHA-256: $backupHash"
    Write-Host "Restored integration: $($integration.id)"
    Write-Host "Credential decryption path: $($probe.status)"
} finally {
    docker @($restoreArgs + @('rm', '-f', '-s', 'deplj-restore')) 2>$null | Out-Null
    docker volume rm $restoreVolume 2>$null | Out-Null
    if (Test-Path -LiteralPath $backupPath) { Remove-Item -LiteralPath $backupPath -Force }
}
