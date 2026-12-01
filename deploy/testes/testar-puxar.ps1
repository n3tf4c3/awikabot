# Testa deploy/puxar-backups.ps1 com um ssh e um scp de mentira, que servem uma pasta local como se
# fosse o host, um defeito por vez.
#
#   powershell -ExecutionPolicy Bypass -File deploy/testes/testar-puxar.ps1
#
# Não usa rede nem chave: tudo acontece numa pasta temporária criada aqui e apagada no fim. Sai
# com 0 quando todos os casos passam.
$ErrorActionPreference = 'Stop'
$script = Join-Path (Split-Path -Parent $PSScriptRoot) 'puxar-backups.ps1'
$raiz = Join-Path ([IO.Path]::GetTempPath()) ("awikabot-teste-puxar-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $raiz | Out-Null

# O ssh de mentira: atende à listagem e à gravação do batimento do puxar-backups.ps1, a partir da
# pasta FALSO_REMOTO.
$falsoSsh = Join-Path $raiz 'ssh-de-mentira.ps1'
Set-Content -LiteralPath $falsoSsh -Encoding ascii -Value @'
$comando = $args[$args.Count - 1]
Add-Content -LiteralPath $env:FALSO_REGISTRO -Value "ssh $comando"
if ($env:FALSO_SSH -eq 'fora') { exit 255 }
if ($comando -cmatch "^umask 077 && mkdir -p '([^']+)' && date \+%s > '([^']+)\.parcial' && mv -f '([^']+)\.parcial' '([^']+)'$") {
    if ($env:FALSO_SSH -eq 'batimento-falha') { exit 1 }
    if ($Matches[2] -cne $Matches[4] -or $Matches[3] -cne $Matches[4]) { exit 2 }
    New-Item -ItemType Directory -Force (Join-Path $env:FALSO_REMOTO $Matches[1]) | Out-Null
    $momento = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    [IO.File]::WriteAllText((Join-Path $env:FALSO_REMOTO $Matches[4]), "$momento`n")
    exit 0
}
if ($comando -notmatch "^cd '([^']+)' && ") { exit 2 }
$origem = Join-Path $env:FALSO_REMOTO $Matches[1]
Get-ChildItem -LiteralPath $origem -Directory -ErrorAction SilentlyContinue | Sort-Object Name | ForEach-Object {
    $instancia = $_.Name
    Get-ChildItem -LiteralPath $_.FullName -Filter '*.tar.age' -File | Sort-Object Name | ForEach-Object { "$instancia/$($_.Name)" }
}
if ($env:FALSO_SSH -eq 'lixo') {
    '../../fora/awikabot-20260101T000000Z.tar.age'
    'uma/awikabot-20260101T000000Z.tar.age;rm -rf ~'
    'UMA/awikabot-20260101T000000Z.tar.age'
}
exit 0
'@
# O scp de mentira: copia <conta@host>:<caminho> da pasta FALSO_REMOTO para o caminho local.
$falsoScp = Join-Path $raiz 'scp-de-mentira.ps1'
Set-Content -LiteralPath $falsoScp -Encoding ascii -Value @'
$remoto = $args[$args.Count - 2]
$local = $args[$args.Count - 1]
Add-Content -LiteralPath $env:FALSO_REGISTRO -Value "scp $remoto"
if ($env:FALSO_SCP -eq 'falha') { exit 1 }
$caminho = $remoto.Substring($remoto.IndexOf(':') + 1)
Copy-Item -LiteralPath (Join-Path $env:FALSO_REMOTO $caminho) -Destination $local
if ($env:FALSO_SCP -eq 'corrompe' -and $local.EndsWith('.tar.age')) { Add-Content -LiteralPath $local -Value 'byte a mais' }
exit 0
'@

$script:casos = 0
$script:falhas = 0
function Confere([string]$caso, [bool]$passou) {
    $script:casos++
    if ($passou) { Write-Output "ok      $caso"; return }
    $script:falhas++
    Write-Output "FALHOU  $caso"
    # O que o script disse na última execução, para ver qual conferência o pegou.
    "$($script:saida)" -split "`r?`n" | Where-Object { $_ -ne '' } | ForEach-Object { Write-Output "        | $_" }
}

$script:rodada = 0
# Um host com os dias dados em cada instância, cada um com o .tar.age, o .tar.age.sha256 e o .tar.sha256.
function Novo-Host([hashtable]$diasPorInstancia) {
    $script:rodada++
    $script:remoto = Join-Path $raiz "remoto-$($script:rodada)"
    $script:destino = Join-Path $raiz "destino-$($script:rodada)"
    $env:FALSO_REMOTO = $script:remoto
    $env:FALSO_REGISTRO = Join-Path $raiz "registro-$($script:rodada).txt"
    Set-Content -LiteralPath $env:FALSO_REGISTRO -Value '' -Encoding ascii
    foreach ($instancia in $diasPorInstancia.Keys) {
        $pasta = Join-Path $script:remoto "backups/$instancia"
        New-Item -ItemType Directory -Force $pasta | Out-Null
        foreach ($dia in $diasPorInstancia[$instancia]) {
            Novo-Dia $pasta $dia
        }
    }
}
function Novo-Dia([string]$pasta, [string]$dia) {
    $cifrado = Join-Path $pasta "$dia.tar.age"
    [IO.File]::WriteAllText($cifrado, "age-encryption.org/v1`ncifrado de $dia`n")
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $cifrado).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$cifrado.sha256", "$hash  $dia.tar.age`n")
    [IO.File]::WriteAllText((Join-Path $pasta "$dia.tar.sha256"), "$('a' * 64)  $dia.tar`n")
}
function Dias([int]$de, [int]$ate) {
    $de..$ate | ForEach-Object { 'awikabot-202601{0:D2}T034500Z' -f $_ }
}
function Puxar([int]$manter = 14, [string]$servidor = 'conta@host', [string]$origem = 'backups', [string]$batimento = '') {
    # O erro que o script escreve ao recusar é parte do resultado, não um defeito do teste.
    $ErrorActionPreference = 'Continue'
    # Um argumento vazio não passa pelo -File do PowerShell 5.1: sem batimento, a opção não vai.
    $extra = @()
    if ($batimento -ne '') { $extra = @('-Batimento', $batimento) }
    $saida = & powershell -NoProfile -ExecutionPolicy Bypass -File $script -Servidor $servidor -Chave 'chave-de-mentira' `
        -Origem $origem -Destino $script:destino -Manter $manter -Ssh $falsoSsh -Scp $falsoScp @extra 2>&1
    $script:estado = $LASTEXITCODE
    $script:saida = ($saida | Out-String)
}
# O batimento gravado no host: uma linha com um momento (segundos desde 1970) entre os dois dados.
function Batimento-Entre([string]$arquivo, [long]$de, [long]$ate) {
    $caminho = Join-Path $script:remoto $arquivo
    if (-not (Test-Path -LiteralPath $caminho)) { return $false }
    $linhas = @(Get-Content -LiteralPath $caminho | Where-Object { $_ -ne '' })
    if ($linhas.Count -ne 1 -or $linhas[0] -cnotmatch '^\d+$') { return $false }
    $sinal = [long]$linhas[0]
    return ($sinal -ge $de -and $sinal -le $ate)
}
function Agora { [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() }
# Os dias completos de uma instância no destino: os três arquivos, o cifrado conferindo com o .sha256.
function Dias-Completos([string]$instancia) {
    $pasta = Join-Path $script:destino $instancia
    @(Get-ChildItem -LiteralPath $pasta -Filter '*.tar.age' -File -ErrorAction SilentlyContinue | Sort-Object Name | Where-Object {
        $dia = $_.Name.Substring(0, $_.Name.Length - 8)
        $linha = (Get-Content -LiteralPath "$($_.FullName).sha256") -split '  '
        (Test-Path -LiteralPath (Join-Path $pasta "$dia.tar.sha256")) -and
            ($linha[0] -eq (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash.ToLowerInvariant())
    } | ForEach-Object { $_.Name.Substring(0, $_.Name.Length - 8) })
}
function Sem-Sobra {
    -not (Get-ChildItem -LiteralPath $script:destino -Recurse -Force -Directory -Filter '.puxando' -ErrorAction SilentlyContinue)
}

try {
    Write-Output '== puxar-backups.ps1'

    Novo-Host @{ uma = (Dias 1 3); outra = (Dias 2 3) }
    Puxar
    Confere 'sem defeito: sai com 0 e traz cada dia de cada instancia, completo e conferido' (
        $script:estado -eq 0 -and ((Dias-Completos 'uma') -join ',') -eq ((Dias 1 3) -join ',') -and
        ((Dias-Completos 'outra') -join ',') -eq ((Dias 2 3) -join ',') -and (Sem-Sobra))
    Confere 'sem defeito: o tar em texto puro nao e pedido ao host' (-not (Select-String -LiteralPath $env:FALSO_REGISTRO -Pattern '\.tar"?$' -Quiet))
    Confere 'sem defeito: o registro fica no destino, com uma linha por dia trazido' (
        @(Select-String -LiteralPath (Join-Path $script:destino 'puxar.log') -Pattern ' ok ').Count -eq 5)

    $antes = @(Get-Content -LiteralPath $env:FALSO_REGISTRO | Where-Object { $_ -like 'scp *' }).Count
    Puxar
    Confere 'de novo, sem nada novo no host: sai com 0 e nao copia nada' (
        $script:estado -eq 0 -and @(Get-Content -LiteralPath $env:FALSO_REGISTRO | Where-Object { $_ -like 'scp *' }).Count -eq $antes -and
        $script:saida -match 'nada novo')

    # Dezesseis dias no host: vêm os quatorze mais recentes. Aqui já havia dois dias de antes, que saem.
    Novo-Host @{ uma = (Dias 3 18) }
    $velha = Join-Path $script:destino 'uma'
    New-Item -ItemType Directory -Force $velha | Out-Null
    foreach ($dia in (Dias 1 2)) { Novo-Dia $velha $dia }
    Puxar
    Confere 'ficam os 14 dias mais recentes: os mais antigos do host nao vem, e os antigos daqui saem com tudo' (
        $script:estado -eq 0 -and ((Dias-Completos 'uma') -join ',') -eq ((Dias 5 18) -join ',') -and
        @(Get-ChildItem -LiteralPath $velha -File | Where-Object { $_.Name -match '2026010[1-4]T' }).Count -eq 0)

    Novo-Host @{ uma = (Dias 1 2) }
    $env:FALSO_SCP = 'corrompe'
    Puxar
    $env:FALSO_SCP = ''
    Confere 'o cifrado chega diferente: sai com erro e o dia nao entra, nem fica sobra' (
        $script:estado -ne 0 -and (Dias-Completos 'uma').Count -eq 0 -and
        @(Get-ChildItem -LiteralPath (Join-Path $script:destino 'uma') -File).Count -eq 0 -and (Sem-Sobra) -and
        $script:saida -match 'chegou diferente')

    Novo-Host @{ uma = (Dias 1 1) }
    $env:FALSO_SCP = 'falha'
    Puxar
    $env:FALSO_SCP = ''
    Confere 'a copia falha: sai com erro, nada entra e nao fica sobra' (
        $script:estado -ne 0 -and @(Get-ChildItem -LiteralPath (Join-Path $script:destino 'uma') -File).Count -eq 0 -and (Sem-Sobra))

    Novo-Host @{ uma = (Dias 1 1) }
    [IO.File]::WriteAllText((Join-Path $script:remoto "backups/uma/$(Dias 1 1).tar.age.sha256"), "$('b' * 64)  outro-arquivo.tar.age`n")
    Puxar
    Confere 'o .sha256 do cifrado fala de outro arquivo: sai com erro e o dia nao entra' (
        $script:estado -ne 0 -and (Dias-Completos 'uma').Count -eq 0 -and $script:saida -match 'formato esperado')

    Novo-Host @{ uma = (Dias 1 1) }
    $env:FALSO_SSH = 'fora'
    Puxar
    $env:FALSO_SSH = ''
    Confere 'o host nao responde: sai com erro e diz isso no registro' (
        $script:estado -ne 0 -and (Select-String -LiteralPath (Join-Path $script:destino 'puxar.log') -Pattern 'nao respondeu' -Quiet))

    Novo-Host @{ uma = (Dias 1 1) }
    $env:FALSO_SSH = 'lixo'
    Puxar
    $env:FALSO_SSH = ''
    Confere 'linhas fora do formato na listagem: sao ignoradas, e nada e pedido nem gravado fora do destino' (
        $script:estado -eq 0 -and ((Dias-Completos 'uma') -join ',') -eq (Dias 1 1) -and
        -not (Test-Path -LiteralPath (Join-Path $raiz 'fora')) -and
        @(Get-ChildItem -LiteralPath $script:destino -Directory | Where-Object { $_.Name -cne 'uma' }).Count -eq 0 -and
        -not (Select-String -LiteralPath $env:FALSO_REGISTRO -Pattern 'scp .*(\.\./|;|UMA)' -CaseSensitive -Quiet) -and
        @(Select-String -LiteralPath (Join-Path $script:destino 'puxar.log') -Pattern 'ignorado').Count -eq 3)

    Novo-Host @{ uma = (Dias 1 2) }
    $comeco = Agora
    Puxar -batimento 'batimentos/awikabot-copia'
    $fim = Agora
    Confere 'com -Batimento e sem falha: grava no host o momento do fim, depois de trazer os dias' (
        $script:estado -eq 0 -and ((Dias-Completos 'uma') -join ',') -eq ((Dias 1 2) -join ',') -and
        (Batimento-Entre 'batimentos/awikabot-copia' $comeco $fim) -and
        (Select-String -LiteralPath (Join-Path $script:destino 'puxar.log') -Pattern 'batimento gravado' -Quiet))
    New-Item -ItemType Directory -Force (Join-Path $script:remoto 'batimentos') | Out-Null
    [IO.File]::WriteAllText((Join-Path $script:remoto 'batimentos/awikabot-copia'), "1000`n")
    Novo-Dia (Join-Path $script:remoto 'backups/uma') (Dias 3 3)
    $gravacoes = @(Select-String -LiteralPath $env:FALSO_REGISTRO -Pattern '^ssh umask').Count
    $env:FALSO_SCP = 'corrompe'
    Puxar -batimento 'batimentos/awikabot-copia'
    $env:FALSO_SCP = ''
    Confere 'com -Batimento e um dia que nao entra: sai com erro e nao toca no batimento' (
        $script:estado -ne 0 -and (Batimento-Entre 'batimentos/awikabot-copia' 1000 1000) -and
        @(Select-String -LiteralPath $env:FALSO_REGISTRO -Pattern '^ssh umask').Count -eq $gravacoes)
    $env:FALSO_SSH = 'batimento-falha'
    Puxar -batimento 'batimentos/awikabot-copia'
    $env:FALSO_SSH = ''
    Confere 'o host nao grava o batimento: sai com erro e diz isso no registro, com os dias trazidos' (
        $script:estado -ne 0 -and ((Dias-Completos 'uma') -join ',') -eq ((Dias 1 3) -join ',') -and
        (Select-String -LiteralPath (Join-Path $script:destino 'puxar.log') -Pattern 'batimento nao foi gravado' -Quiet))

    Novo-Host @{ uma = (Dias 1 1) }
    $recusados = @('-x', '../batimento', 'batimentos/../../x', '/etc/batimento', "batimento'; rm -rf ~; echo '", 'batimentos/') | Where-Object {
        Puxar -batimento $_
        $script:estado -ne 0
    }
    Confere 'batimento fora do formato: recusa antes de falar com o host' (
        $recusados.Count -eq 6 -and -not (Select-String -LiteralPath $env:FALSO_REGISTRO -Pattern '^(ssh|scp) ' -Quiet))

    Novo-Host @{ uma = (Dias 1 1) }
    Puxar -servidor 'conta@host;rm -rf ~'
    $semServidor = $script:estado -ne 0
    Puxar -origem "backups'; rm -rf ~; echo '"
    $semOrigem = $script:estado -ne 0
    Puxar -origem '../backups'
    Confere 'servidor ou pasta de origem fora do formato: recusa antes de falar com o host' (
        $semServidor -and $semOrigem -and $script:estado -ne 0 -and
        -not (Select-String -LiteralPath $env:FALSO_REGISTRO -Pattern '^(ssh|scp) ' -Quiet))
} finally {
    Remove-Item -LiteralPath $raiz -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item Env:FALSO_REMOTO, Env:FALSO_REGISTRO, Env:FALSO_SSH, Env:FALSO_SCP -ErrorAction SilentlyContinue
}

Write-Output ''
if ($script:falhas -eq 0) {
    Write-Output "Passaram os $($script:casos) casos."
    exit 0
}
Write-Output "Falharam $($script:falhas) de $($script:casos) casos."
exit 1
