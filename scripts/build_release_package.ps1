# 开心输入法 - 自动构建和打包脚本
# 生成时间戳版本的安装器并备份源代码

param(
    [switch]$SkipTests,
    [switch]$SkipBackup,
    [string]$OutputDir = ".\dist"
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot

Write-Host "=== 开心输入法构建脚本 ===" -ForegroundColor Cyan
Write-Host "时间: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')" -ForegroundColor Gray

# 运行测试（如果未跳过）
if (-not $SkipTests) {
    Write-Host "`n运行测试..." -ForegroundColor Cyan
    Push-Location $repoRoot
    try {
        cargo run --locked --release -p kaixin-pinyin --bin bake_model
        if ($LASTEXITCODE -ne 0) {
            throw "生成测试所需的 model-data 失败"
        }
        cargo test --locked --workspace --release
        if ($LASTEXITCODE -ne 0) {
            Write-Host "✗ 测试失败，终止构建" -ForegroundColor Red
            exit 1
        }
        Write-Host "✓ 测试通过" -ForegroundColor Green
    } finally {
        Pop-Location
    }
}

# 构建安装器
Write-Host "`n构建安装器..." -ForegroundColor Cyan
Push-Location $repoRoot
try {
    if ($SkipTests) {
        # xtask release 默认会跑 clippy/测试/冒烟，-SkipTests 需要透传
        & .\build_latest_installers.cmd --skip-tests
    } else {
        & .\build_latest_installers.cmd
    }
    if ($LASTEXITCODE -ne 0) {
        Write-Host "✗ 构建失败" -ForegroundColor Red
        exit 1
    }
} finally {
    Pop-Location
}

# 使用 xtask 本次发布的清单，忽略 dist 中历史遗留的安装包。
$version = (Get-Content -LiteralPath (Join-Path $repoRoot 'VERSION') -Raw -Encoding UTF8).Trim()
$distDir = Join-Path $repoRoot 'dist'
$reportPath = Join-Path $distDir "release-$version.json"
$report = Get-Content -LiteralPath $reportPath -Raw -Encoding UTF8 | ConvertFrom-Json
$records = @($report.installers)
if ($report.version -ne $version -or $records.Count -ne 1) {
    throw "发布清单应包含版本 $version 的一个管理员安装器：$reportPath"
}

$record = $records[0]
$expectedName = '^kaixin-setup-ocr-' + [regex]::Escape($version) + '-[0-9]{8}-[0-9]{6}\.exe$'
if ($record.name -notmatch $expectedName) {
    throw "管理员安装器文件名有误：$($record.name)"
}
$installerPath = Join-Path $distDir $record.name
$hash = (Get-FileHash -LiteralPath $installerPath -Algorithm SHA256).Hash
if ($hash -ne $record.sha256) {
    throw "管理员安装器的 SHA-256 与发布清单不一致：$installerPath"
}
Write-Host "管理员安装器：$installerPath" -ForegroundColor Green

# xtask 已经按发布版本备份并核验源码，无需再次压缩。
if (-not $SkipBackup) {
    $backupPath = Join-Path $repoRoot $report.source_backup
    if (-not (Test-Path -LiteralPath $backupPath -PathType Leaf)) {
        throw "缺少发布清单指定的源码备份：$backupPath"
    }
    Write-Host "源代码备份：$backupPath" -ForegroundColor Green
}

$checksumDir = if ([IO.Path]::IsPathRooted($OutputDir)) { $OutputDir } else { Join-Path $repoRoot $OutputDir }
[void][IO.Directory]::CreateDirectory($checksumDir)
$checksumFile = Join-Path $checksumDir 'SHA256SUMS.txt'
"$hash  $($record.name)" | Out-File -LiteralPath $checksumFile -Encoding UTF8
Write-Host "校验和：$checksumFile" -ForegroundColor Green
Write-Host "版本：$version"
