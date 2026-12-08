[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$previousMasterKey = $env:DEPLJ_MASTER_KEY
$previousSetupToken = $env:DEPLJ_SETUP_TOKEN
$previousImage = $env:DEPLJ_IMAGE
$previousPublicUrl = $env:DEPLJ_PUBLIC_URL
$previousHostAddress = $env:DEPLJ_HOST_ADDRESS

function Assert-ImmutableImageReference {
    param(
        [Parameter(Mandatory)]
        [string]$Image,
        [Parameter(Mandatory)]
        [string]$Stack,
        [switch]$RequireReleaseTag
    )

    if ($Image -match '@sha256:[a-f0-9]{64}$') {
        return
    }

    $lastSlash = $Image.LastIndexOf('/')
    $lastColon = $Image.LastIndexOf(':')
    if ($lastColon -le $lastSlash) {
        throw "$Stack resolves an untagged image: $Image"
    }

    $tag = $Image.Substring($lastColon + 1)
    if ($tag -eq 'latest') {
        throw "$Stack resolves a forbidden latest tag: $Image"
    }
    if ($RequireReleaseTag -and $tag -notmatch '^\d+\.\d+\.\d+$') {
        throw "$Stack must resolve DEEPLOi to an exact semantic version tag or digest: $Image"
    }
}

$stacks = @(
    @{ Name = 'Compose production'; File = 'compose.yaml'; RequireReleaseTag = $true },
    @{ Name = 'Compose demo'; File = 'compose.demo.yaml'; RequireReleaseTag = $false },
    @{ Name = 'Compose bundled runtime preview'; File = 'compose.bundled.yaml'; RequireReleaseTag = $false },
    @{ Name = 'Portainer production'; File = 'deploy/portainer/compose.yaml'; RequireReleaseTag = $true }
)

try {
    $env:DEPLJ_MASTER_KEY = 'release-gate-placeholder-master-key'
    $env:DEPLJ_SETUP_TOKEN = 'release-gate-placeholder-setup-token'
    $env:DEPLJ_IMAGE = 'ghcr.io/archways404/deplj:1.0.0'
    $env:DEPLJ_PUBLIC_URL = 'https://deploy.example.com'
    $env:DEPLJ_HOST_ADDRESS = '192.168.1.10'

    $evidence = foreach ($stack in $stacks) {
        $composePath = Join-Path $repoRoot $stack.File
        $composeArgs = @('compose', '--project-directory', $repoRoot, '-f', $composePath, 'config', '--images')
        if ($stack.RequireReleaseTag) {
            $stackYaml = Get-Content -LiteralPath $composePath -Raw
            if ($stackYaml -notmatch '(?m)^\s+image:\s*"\$\{DEPLJ_IMAGE:\?.+\}"\s*$') {
                throw "$($stack.Name) must require an explicit DEPLJ_IMAGE"
            }
        }
        $images = @(& docker @composeArgs)
        if ($LASTEXITCODE -ne 0) {
            throw "docker compose config failed for $($stack.Name) with exit code $LASTEXITCODE"
        }
        if ($images.Count -eq 0) {
            throw "$($stack.Name) did not resolve an image"
        }

        foreach ($image in $images) {
            Assert-ImmutableImageReference -Image $image -Stack $stack.Name -RequireReleaseTag:$stack.RequireReleaseTag
            if ($stack.RequireReleaseTag -and $image -ne $env:DEPLJ_IMAGE) {
                throw "$($stack.Name) must use the exact DEPLJ_IMAGE supplied by the operator: $image"
            }
            [pscustomobject]@{
                Stack = $stack.Name
                Image = $image
            }
        }
    }

    $releaseWorkflow = Get-Content -LiteralPath (Join-Path $repoRoot '.github/workflows/release.yml') -Raw
    if ($releaseWorkflow -notmatch '(?m)^\s*flavor: latest=false\s*$') {
        throw 'The release workflow must disable automatic latest tags'
    }
    if ($releaseWorkflow -notmatch 'type=semver,pattern=\{\{version\}\}') {
        throw 'The release workflow must publish the exact semantic version tag'
    }
    if ($releaseWorkflow -notmatch 'subject-digest:\s*\$\{\{\s*steps\.publish\.outputs\.digest\s*\}\}') {
        throw 'The release workflow must attest the immutable build digest'
    }

    $evidence | Format-Table -AutoSize
    Write-Host 'Image gate passed. Installation stacks accept an explicit version pin and the workflow publishes exact tags and supports attestation of the combined digest.'
}
finally {
    $env:DEPLJ_MASTER_KEY = $previousMasterKey
    $env:DEPLJ_SETUP_TOKEN = $previousSetupToken
    $env:DEPLJ_IMAGE = $previousImage
    $env:DEPLJ_PUBLIC_URL = $previousPublicUrl
    $env:DEPLJ_HOST_ADDRESS = $previousHostAddress
}
