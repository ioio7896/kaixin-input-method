# 开心输入法 - GitHub 上传前敏感信息清理脚本
# 在上传到 https://github.com/ioio7896/kaixin-input-method 前运行

param(
    [switch]$DryRun,
    [switch]$Verbose
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot

Write-Host "=== 开心输入法敏感信息清理检查 ===" -ForegroundColor Cyan
Write-Host "仓库路径: $repoRoot" -ForegroundColor Gray

# 敏感文件模式列表
$sensitivePatterns = @(
    "*.pfx", "*.p12", "*.pem", "*.key",
    ".env", ".env.*",
    "*.local.ini", "config.private.ini",
    ".cargo/credentials*",
    "id_rsa*", "id_dsa*", "id_ecdsa*", "id_ed25519*",
    "kaixin.ini", "user_dict.*", "clipboard_store.*",
    "ocr_history.sqlite*", "runtime_events.sqlite*",
    "engine_capability.dat", "engine_capability.token",
    "*.log", "*.dmp", "kaixin-diagnostics-*",
    "20??_??_??-??_??_??*"
)

# 检查敏感文件
$foundSensitive = @()
foreach ($pattern in $sensitivePatterns) {
    $files = Get-ChildItem -Path $repoRoot -Filter $pattern -Recurse -ErrorAction SilentlyContinue
    if ($files) {
        $foundSensitive += $files
    }
}

if ($foundSensitive.Count -gt 0) {
    Write-Host "`n⚠ 发现 $($foundSensitive.Count) 个敏感文件:" -ForegroundColor Yellow
    foreach ($file in $foundSensitive | Select-Object -First 10) {
        $relativePath = $file.FullName.Replace($repoRoot, "").TrimStart("\", "/")
        Write-Host "  - $relativePath" -ForegroundColor Yellow
    }
    if ($foundSensitive.Count -gt 10) {
        Write-Host "  ... 以及 $($foundSensitive.Count - 10) 个其他文件" -ForegroundColor Yellow
    }
} else {
    Write-Host "✓ 未发现敏感文件" -ForegroundColor Green
}

# 检查代码中的硬编码路径
Write-Host "`n检查硬编码路径..." -ForegroundColor Cyan
$pathPatterns = @(
    '[A-Z]:[\\/]+Users[\\/]+[^\\/]+[\\/]',
    '%USERPROFILE%\\[^\\s]+',
    '192\.168\.',
    '10\.0\.',
    '127\.0\.0\.1'
)

$codeFiles = Get-ChildItem -Path $repoRoot -Include "*.rs","*.toml","*.md" -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\target\\' -and $_.FullName -notmatch '\\build\\' }

$pathIssues = @()
foreach ($file in $codeFiles) {
    $content = Get-Content $file.FullName -Raw -ErrorAction SilentlyContinue
    if ($content) {
        foreach ($pattern in $pathPatterns) {
            if ($content -match $pattern) {
                $pathIssues += [PSCustomObject]@{
                    File = $file.FullName.Replace($repoRoot, "").TrimStart("\", "/")
                    Pattern = $pattern
                }
                break
            }
        }
    }
}

if ($pathIssues.Count -gt 0) {
    Write-Host "⚠ 发现 $($pathIssues.Count) 个文件包含可疑路径:" -ForegroundColor Yellow
    $pathIssues | Select-Object -First 5 | ForEach-Object {
        Write-Host "  - $($_.File)" -ForegroundColor Yellow
    }
} else {
    Write-Host "✓ 未发现硬编码路径" -ForegroundColor Green
}

# 检查 git 状态
Write-Host "`n检查 Git 状态..." -ForegroundColor Cyan
Push-Location $repoRoot
try {
    $gitStatus = git status --porcelain 2>&1
    if ($LASTEXITCODE -eq 0) {
        $untrackedFiles = $gitStatus | Where-Object { $_ -match '^\?\?' }
        if ($untrackedFiles) {
            Write-Host "发现 $($untrackedFiles.Count) 个未跟踪文件" -ForegroundColor Yellow
            $untrackedFiles | Select-Object -First 5 | ForEach-Object {
                Write-Host "  $_" -ForegroundColor Gray
            }
        } else {
            Write-Host "✓ 无未跟踪文件" -ForegroundColor Green
        }
    }
} finally {
    Pop-Location
}

# 检查 .gitignore 覆盖度
Write-Host "`n检查 .gitignore 配置..." -ForegroundColor Cyan
$gitignorePath = Join-Path $repoRoot ".gitignore"
if (Test-Path $gitignorePath) {
    $gitignoreContent = Get-Content $gitignorePath -Raw
    $missingPatterns = @()

    $requiredPatterns = @("*.pfx", "*.pem", ".env", "*.log", "kaixin.ini")
    foreach ($pattern in $requiredPatterns) {
        if ($gitignoreContent -notmatch [regex]::Escape($pattern)) {
            $missingPatterns += $pattern
        }
    }

    if ($missingPatterns.Count -eq 0) {
        Write-Host "✓ .gitignore 配置完整" -ForegroundColor Green
    } else {
        Write-Host "⚠ .gitignore 缺少以下模式:" -ForegroundColor Yellow
        $missingPatterns | ForEach-Object { Write-Host "  - $_" -ForegroundColor Yellow }
    }
}

# 总结
Write-Host "`n=== 检查完成 ===" -ForegroundColor Cyan
$issues = $foundSensitive.Count + $pathIssues.Count
if ($issues -eq 0) {
    Write-Host "✓ 未发现敏感信息，可以安全上传到 GitHub" -ForegroundColor Green
    exit 0
} else {
    Write-Host "⚠ 发现 $issues 个潜在问题，请检查后再上传" -ForegroundColor Yellow
    exit 1
}
