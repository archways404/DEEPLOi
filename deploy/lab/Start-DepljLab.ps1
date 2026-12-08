[CmdletBinding()]
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$labRoot = $PSScriptRoot
$repoRoot = (Resolve-Path (Join-Path $labRoot '..\..')).Path
$envFile = Join-Path $labRoot '.lab.env'
$artifactDir = Join-Path $labRoot 'artifacts'
$composeFile = Join-Path $labRoot 'compose.yaml'
$fixtureFile = Join-Path $labRoot 'fixtures\workloads.yaml'

function Write-Utf8NoBom([string]$Path, [string[]]$Lines) {
    [IO.File]::WriteAllLines($Path, $Lines, (New-Object Text.UTF8Encoding($false)))
}

docker info --format '{{.ServerVersion}}' | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Docker Desktop is not available.' }

if (-not (Test-Path -LiteralPath $envFile)) {
    $masterBytes = New-Object byte[] 32
    $random = [Security.Cryptography.RandomNumberGenerator]::Create()
    try { $random.GetBytes($masterBytes) } finally { $random.Dispose() }
    $masterKey = [Convert]::ToBase64String($masterBytes)
    $setupToken = -join ((1..48) | ForEach-Object { 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'[(Get-Random -Maximum 62)] })
    Write-Utf8NoBom -Path $envFile -Lines @(
        "DEPLJ_MASTER_KEY=$masterKey"
        "DEPLJ_SETUP_TOKEN=$setupToken"
    )
}

$composeArgs = @('compose', '--project-directory', $labRoot, '--env-file', $envFile, '-f', $composeFile)
$upArgs = $composeArgs + @('up', '-d')
if (-not $SkipBuild) { $upArgs += '--build' }
docker @upArgs
if ($LASTEXITCODE -ne 0) { throw 'The lab containers did not start.' }

$deadline = (Get-Date).AddMinutes(5)
do {
    Start-Sleep -Seconds 3
    docker @($composeArgs + @('exec', '-T', 'remote-docker', 'docker', 'info')) 2>$null | Out-Null
    $remoteDockerReady = $LASTEXITCODE -eq 0
} until ($remoteDockerReady -or (Get-Date) -gt $deadline)
if (-not $remoteDockerReady) { throw 'The separate Docker daemon did not become ready within five minutes. Run docker compose logs remote-docker.' }

docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', 'context', 'inspect', 'deplj-lab-remote')) 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) {
    docker @($composeArgs + @(
        'exec', '-T', 'deplj', 'docker', 'context', 'create', 'deplj-lab-remote',
        '--docker', 'host=tcp://docker:2376,ca=/certs/remote-client/ca.pem,cert=/certs/remote-client/cert.pem,key=/certs/remote-client/key.pem'
    ))
    if ($LASTEXITCODE -ne 0) { throw 'The separate Docker context could not be created inside DEEPLOi.' }
}
docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', 'deplj-lab-remote', 'version', '--format', '{{.Server.Version}}')) | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'DEEPLOi could not negotiate TLS with the separate Docker daemon.' }

$deadline = (Get-Date).AddMinutes(5)
do {
    Start-Sleep -Seconds 4
    docker @($composeArgs + @('exec', '-T', 'k3s', 'kubectl', 'get', '--raw=/readyz')) 2>$null | Out-Null
    $ready = $LASTEXITCODE -eq 0
} until ($ready -or (Get-Date) -gt $deadline)
if (-not $ready) { throw 'k3s did not become ready within five minutes. Run docker compose logs k3s.' }

Get-Content -LiteralPath $fixtureFile -Raw | docker @($composeArgs + @('exec', '-T', 'k3s', 'kubectl', 'apply', '-f', '-'))
if ($LASTEXITCODE -ne 0) { throw 'The acceptance workloads could not be applied.' }

New-Item -ItemType Directory -Path $artifactDir -Force | Out-Null
$rawKubeconfig = docker @($composeArgs + @('exec', '-T', 'k3s', 'cat', '/etc/rancher/k3s/k3s.yaml'))
if ($LASTEXITCODE -ne 0) { throw 'The lab kubeconfig could not be read.' }
Write-Utf8NoBom -Path (Join-Path $artifactDir 'kubeconfig-for-deplj.yaml') -Lines $rawKubeconfig.Replace('https://127.0.0.1:6443', 'https://k3s:6443')
Write-Utf8NoBom -Path (Join-Path $artifactDir 'kubeconfig-for-host.yaml') -Lines $rawKubeconfig.Replace('https://127.0.0.1:6443', 'https://127.0.0.1:6445')

$settings = Get-Content -LiteralPath $envFile | ConvertFrom-StringData
Write-Host ''
Write-Host 'Disposable DEEPLOi acceptance lab is ready.' -ForegroundColor Green
Write-Host 'DEEPLOi:    http://localhost:8084'
Write-Host 'Nginx UI: http://localhost:8085'
Write-Host 'Remote Docker: private mTLS context deplj-lab-remote (no host port)'
Write-Host 'Docker context volume: secret-bearing and disposable; it contains a copied mTLS client key'
Write-Host "Setup token: $($settings.DEPLJ_SETUP_TOKEN)"
Write-Host "Kubeconfig to paste into DEEPLOi: $artifactDir\kubeconfig-for-deplj.yaml"
Write-Host 'Remote Docker acceptance: .\deploy\lab\Invoke-RemoteDockerAcceptance.ps1'
Write-Host 'Backup/restore acceptance: .\deploy\lab\Invoke-BackupRestoreAcceptance.ps1'
Write-Host 'Nginx UI install secret: docker compose -f deploy/lab/compose.yaml exec nginx-ui cat /etc/nginx-ui/.install_secret'
