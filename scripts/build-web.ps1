$ErrorActionPreference = "Stop"

Write-Host "Building MoLian Server UI..." -ForegroundColor Cyan
Push-Location "$PSScriptRoot\..\web\server-ui"
try {
    npm run build
} finally {
    Pop-Location
}

Write-Host "Building MoLian Client UI..." -ForegroundColor Cyan
Push-Location "$PSScriptRoot\..\web\client-ui"
try {
    npm run build
} finally {
    Pop-Location
}

Write-Host "Both Web UIs built successfully." -ForegroundColor Green
