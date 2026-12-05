# Run cargo with Visual Studio 2022 BuildTools env (fixes missing msvcrt.lib
# when the default link.exe is from an incomplete VS 18 install).

$vsDev = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat"
if (-not (Test-Path $vsDev)) {
    Write-Error "VsDevCmd.bat not found at $vsDev"
    exit 1
}

$joined = ($args | ForEach-Object {
        if ($_ -match '\s') { '"' + $_ + '"' } else { $_ }
    }) -join ' '

cmd /c "`"$vsDev`" -arch=x64 >nul && cargo $joined"
exit $LASTEXITCODE
