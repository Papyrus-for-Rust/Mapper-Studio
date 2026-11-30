param(
    [string]$OutputDirectory,
    [ValidateSet('monument_policy', 'map_qa')][string]$Example = 'monument_policy'
)
if (!$OutputDirectory) {
    $OutputDirectory = "artifacts/plugins/sdk-$($Example.Replace('_', '-'))"
}
$ErrorActionPreference = 'Stop'
$workspace = Split-Path -Parent $PSScriptRoot
$artifact = $null
& cargo build --manifest-path (Join-Path $workspace 'Cargo.toml') -p mapper-plugin-sdk --example $Example -j 1 --locked --message-format=json-render-diagnostics | ForEach-Object {
    $event = $_ | ConvertFrom-Json
    if ($event.reason -eq 'compiler-artifact' -and $event.executable -and $event.target.name -eq $Example -and $event.target.kind -contains 'example') {
        $artifact = $event.executable
    }
    if ($event.reason -eq 'compiler-message' -and $event.message.rendered) {
        Write-Host $event.message.rendered.TrimEnd()
    }
}
if ($LASTEXITCODE -ne 0) { throw 'Plugin SDK example build failed.' }
if (-not $artifact -or -not (Test-Path -LiteralPath $artifact -PathType Leaf)) { throw 'Cargo did not report the plugin executable.' }
$directory = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Path $directory -Force | Out-Null
$exeName = $Example.Replace('_', '-') + '.exe'
$exe = Join-Path $directory $exeName
Copy-Item -LiteralPath $artifact -Destination $exe -Force
$manifestPath = Join-Path $directory 'mapper-plugin.json'
$manifest = [ordered]@{
    format = 'papyrus-mapper-plugin'
    api_version = 1
    id = 'papyrus.example.sdk-monument-policy'
    name = 'Monument policy'
    version = '0.1.0'
    description = 'Set whether a recipe generates monuments.'
    executable = 'monument-policy.exe'
    executable_sha256 = (Get-FileHash -LiteralPath $exe).Hash.ToLowerInvariant()
    capabilities = @('recipe.transform', 'recipe.inspect')
    actions = @([ordered]@{
        id = 'set-monument-policy'
        title = 'Set monument generation'
        description = 'Change monument generation for this recipe.'
        parameters = @([ordered]@{
            id = 'enabled'
            label = 'Generate monuments'
            control = [ordered]@{ type = 'boolean'; default = $true }
        })
    }, [ordered]@{
        id = 'check-monument-policy'
        title = 'Check monument policy'
        description = 'Report required targets and whether monuments are disabled.'
        capability = 'recipe.inspect'
        parameters = @()
    })
}
if ($Example -eq 'map_qa') {
    $manifest.id = 'papyrus.example.map-qa'
    $manifest.name = 'Map QA'
    $manifest.description = 'Check monument placement and inspect road and rail connections.'
    $manifest.executable = $exeName
    $manifest.capabilities = @('map.inspect')
    $manifest.actions = @([ordered]@{
        id = 'check-map'
        title = 'Check generated map'
        description = 'Report missing required monuments and flag paths with no nearby endpoint join.'
        capability = 'map.inspect'
        parameters = @([ordered]@{
            id = 'join_radius_m'
            label = 'Join radius (m)'
            control = [ordered]@{ type = 'number'; default = 8; min = 1; max = 100 }
        })
    })
}
$manifest | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $manifestPath -Encoding utf8NoBOM
Write-Output $manifestPath
