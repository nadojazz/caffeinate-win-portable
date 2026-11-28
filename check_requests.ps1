$exe = "C:\Users\nado6\Dev\test\target\release\caffeinate_win.exe"
$out = "C:\Users\nado6\Dev\test\requests.txt"

$p = Start-Process -FilePath $exe -ArgumentList "-d","-t","8" -PassThru
Start-Sleep -Milliseconds 800
powercfg /requests | Out-File $out -Encoding utf8
$p.WaitForExit(20000) | Out-Null

Write-Host "Termine. Resultat dans $out"
Read-Host "Appuyez sur Entree pour fermer"
