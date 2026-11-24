[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$labRoot = $PSScriptRoot
$envFile = Join-Path $labRoot '.lab.env'
$composeFile = Join-Path $labRoot 'compose.yaml'

if (-not (Test-Path -LiteralPath $envFile)) {
    throw "No lab environment file exists at $envFile. Nothing was removed."
}

docker compose --project-directory $labRoot --env-file $envFile -f $composeFile down --volumes --remove-orphans
if ($LASTEXITCODE -ne 0) { throw 'The lab could not be stopped cleanly.' }
Write-Host 'Removed the deplj-acceptance control plane, separate Docker daemon, registry, cluster, proxy, network, and named volumes.' -ForegroundColor Green
