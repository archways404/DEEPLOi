$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSCommandPath))
$frontendRoot = Join-Path $repoRoot 'frontend'
$composeFile = Join-Path $PSScriptRoot 'compose.yaml'
$envFile = Join-Path $PSScriptRoot '.lab.env'
$composeArgs = @('compose', '--project-directory', $PSScriptRoot, '--env-file', $envFile, '-f', $composeFile, '--profile', 'nginx-contract')
$saved = @{
    BaseUrl = $env:DEPLJ_ACCEPTANCE_BASE_URL
    Context = $env:DEPLJ_ACCEPTANCE_CONTEXT
    SourceSha = $env:DEPLJ_ACCEPTANCE_SOURCE_SHA
    NginxBaseUrl = $env:DEPLJ_NGINX_UI_BASE_URL
    NginxInternalUrl = $env:DEPLJ_NGINX_UI_INTERNAL_URL
    NginxToken = $env:DEPLJ_NGINX_UI_TOKEN
}

try {
    docker @($composeArgs + @('up', '-d', '--force-recreate', '--renew-anon-volumes', 'nginx-ui-contract'))
    if ($LASTEXITCODE -ne 0) { throw 'The Nginx UI contract container did not start.' }
    $deadline = (Get-Date).AddMinutes(3)
    do {
        Start-Sleep -Seconds 3
        $state = docker inspect --format '{{.State.Health.Status}}' deplj-acceptance-nginx-ui-contract-1 2>$null
    } until ($state -eq 'healthy' -or (Get-Date) -gt $deadline)
    if ($state -ne 'healthy') { throw "The Nginx UI contract container did not become healthy: $state" }

    docker @($composeArgs + @('exec', '-T', 'nginx-ui-contract', 'sh', '-c', "mkdir -p /etc/nginx/sites-available /etc/nginx/sites-enabled; grep -q 'sites-enabled' /etc/nginx/nginx.conf || sed -i '/include \/etc\/nginx\/conf.d\/\*.conf;/a\    include /etc/nginx/sites-enabled/*;' /etc/nginx/nginx.conf; nginx -t; nginx -s reload"))
    if ($LASTEXITCODE -ne 0) { throw 'The Nginx UI contract container could not enable the documented sites-enabled include.' }

    $env:DEPLJ_NGINX_UI_BASE_URL = 'http://127.0.0.1:8087'
    $adminToken = node (Join-Path $frontendRoot 'e2e\nginx-ui-login.mjs')
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($adminToken)) { throw 'Nginx UI administrator authentication failed.' }
    $expiresAt = (Get-Date).ToUniversalTime().AddHours(2).ToString('o')
    $tokenJson = $adminToken | docker @($composeArgs + @('exec', '-T', 'nginx-ui-contract', 'nginx-ui', 'ctl', '--endpoint', 'http://127.0.0.1:9000', '--token-stdin', 'tokens', 'create', '--name', 'deplj-acceptance', '--scope', 'api:write', '--expires-at', $expiresAt))
    if ($LASTEXITCODE -ne 0) { throw 'Nginx UI service-token creation failed.' }
    $serviceToken = ($tokenJson -join "`n" | ConvertFrom-Json).token
    if ([string]::IsNullOrWhiteSpace($serviceToken)) { throw 'Nginx UI did not return a service token.' }

    $env:DEPLJ_ACCEPTANCE_BASE_URL = 'http://127.0.0.1:8084'
    $env:DEPLJ_ACCEPTANCE_CONTEXT = 'deplj-lab-remote'
    $env:DEPLJ_ACCEPTANCE_SOURCE_SHA = '59de32fd44f50ba06926a43d90b567e33aa39236'
    $env:DEPLJ_NGINX_UI_INTERNAL_URL = 'http://nginx-ui-contract:9000'
    $env:DEPLJ_NGINX_UI_TOKEN = $serviceToken
    Push-Location $repoRoot
    try {
        npm --prefix frontend run test:acceptance:nginx-ui
        if ($LASTEXITCODE -ne 0) { throw "Nginx UI contract acceptance exited with code $LASTEXITCODE" }
    }
    finally {
        Pop-Location
    }
}
finally {
    $env:DEPLJ_ACCEPTANCE_BASE_URL = $saved.BaseUrl
    $env:DEPLJ_ACCEPTANCE_CONTEXT = $saved.Context
    $env:DEPLJ_ACCEPTANCE_SOURCE_SHA = $saved.SourceSha
    $env:DEPLJ_NGINX_UI_BASE_URL = $saved.NginxBaseUrl
    $env:DEPLJ_NGINX_UI_INTERNAL_URL = $saved.NginxInternalUrl
    $env:DEPLJ_NGINX_UI_TOKEN = $saved.NginxToken
    docker @($composeArgs + @('rm', '-s', '-f', '-v', 'nginx-ui-contract')) | Out-Null
}
