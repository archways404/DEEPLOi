[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$previousMasterKey = $env:DEPLJ_MASTER_KEY
$previousSetupToken = $env:DEPLJ_SETUP_TOKEN
$previousImage = $env:DEPLJ_IMAGE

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
        throw "$Stack must resolve DEPLj to an exact semantic version tag or digest: $Image"
    }
}

$stacks = @(
    @{ Name = 'Compose production'; File = 'compose.yaml'; RequireReleaseTag = $true },
    @{ Name = 'Compose demo'; File = 'compose.demo.yaml'; RequireReleaseTag = $false },
    @{ Name = 'Portainer production'; File = 'deploy/portainer/compose.yaml'; RequireReleaseTag = $true }
)

try {
    $env:DEPLJ_MASTER_KEY = 'release-gate-placeholder-master-key'
    $env:DEPLJ_SETUP_TOKEN = 'release-gate-placeholder-setup-token'
    $env:DEPLJ_IMAGE = $null

    $evidence = foreach ($stack in $stacks) {
        $composePath = Join-Path $repoRoot $stack.File
        $images = @(& docker compose --project-directory $repoRoot -f $composePath config --images)
        if ($LASTEXITCODE -ne 0) {
            throw "docker compose config failed for $($stack.Name) with exit code $LASTEXITCODE"
        }
        if ($images.Count -eq 0) {
            throw "$($stack.Name) did not resolve an image"
        }

        foreach ($image in $images) {
            Assert-ImmutableImageReference -Image $image -Stack $stack.Name -RequireReleaseTag:$stack.RequireReleaseTag
            if ($stack.RequireReleaseTag -and $image -notmatch '^ghcr\.io/archways404/deplj[:@]') {
                throw "$($stack.Name) must point to the DEPLj release workflow's GHCR repository: $image"
            }
            [pscustomobject]@{
                Stack = $stack.Name
                Image = $image
            }
        }
    }

    $releaseWorkflow = Get-Content -LiteralPath (Join-Path $repoRoot '.github/workflows/release.yml') -Raw
    if ($releaseWorkflow -match '(?m)^\s*type=raw,value=latest\s*$') {
        throw 'The release workflow publishes the forbidden latest tag'
    }
    if ($releaseWorkflow -notmatch 'type=semver,pattern=\{\{version\}\}') {
        throw 'The release workflow must publish the exact semantic version tag'
    }
    if ($releaseWorkflow -notmatch 'subject-digest:\s*\$\{\{\s*steps\.build\.outputs\.digest\s*\}\}') {
        throw 'The release workflow must attest the immutable build digest'
    }

    $evidence | Format-Table -AutoSize
    Write-Host 'Immutable image gate passed: production stacks use exact version tags or digests, and the release workflow publishes and attests the exact version digest.'
}
finally {
    $env:DEPLJ_MASTER_KEY = $previousMasterKey
    $env:DEPLJ_SETUP_TOKEN = $previousSetupToken
    $env:DEPLJ_IMAGE = $previousImage
}
