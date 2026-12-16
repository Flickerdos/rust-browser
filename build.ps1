# Сборка Rust Browser и установщика.
# Результат: dist\rust_browser.exe и dist\RustBrowserSetup.exe
Set-Location $PSScriptRoot
# Путь проекта длинный, а MSVC-линкер не любит пути длиннее 260 символов — собираем в TEMP.
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'rbt' }
$target = $env:CARGO_TARGET_DIR

Write-Host '1/2  Собираю браузер…' -ForegroundColor Cyan
cargo build --release -p rust_browser
if ($LASTEXITCODE) { exit $LASTEXITCODE }

Write-Host '2/2  Собираю установщик (браузер встраивается внутрь)…' -ForegroundColor Cyan
cargo build --release -p rb-installer
if ($LASTEXITCODE) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item (Join-Path $target 'release\rust_browser.exe') dist\ -Force
Copy-Item (Join-Path $target 'release\RustBrowserSetup.exe') dist\ -Force
Get-ChildItem dist | Select-Object Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 2) } } | Format-Table
Write-Host 'Готово: dist\RustBrowserSetup.exe' -ForegroundColor Green

# Обновить установленный браузер (на него указывают «Пуск» и закреп на панели задач).
$installed = Join-Path $env:LOCALAPPDATA 'Programs\Rust Browser\rust_browser.exe'
if (Test-Path $installed) {
    $running = Get-CimInstance Win32_Process -Filter "Name='rust_browser.exe'" | Where-Object { $_.ExecutablePath -eq $installed }
    if ($running) {
        Write-Host 'Установленный браузер сейчас открыт — закройте его и запустите build.ps1 ещё раз, чтобы обновить.' -ForegroundColor Yellow
    } else {
        $p = Start-Process 'dist\RustBrowserSetup.exe' -ArgumentList '--silent' -PassThru -Wait
        if ($p.ExitCode -eq 0) { Write-Host "Установленный браузер обновлён: $installed" -ForegroundColor Green }
        else { Write-Host 'Не удалось обновить установленный браузер.' -ForegroundColor Red }
    }
}