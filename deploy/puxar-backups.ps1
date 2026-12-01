# Traz para este computador os backups cifrados que o deploy/backup-diario.sh grava no host do
# servidor, e confere cada um pelo SHA-256 antes de ele ganhar o nome final.
#
#   powershell -ExecutionPolicy Bypass -File deploy/puxar-backups.ps1 -Servidor <conta@host> -Chave <chave SSH> -Origem <pasta no host> -Destino <pasta local> [-Batimento <arquivo no host>]
#
# Para cada instância (cada pasta de <Origem> no host), traz os dias que faltam entre os MANTER
# (14) mais recentes: o .tar.age, o .tar.age.sha256 e o .tar.sha256, que confere o tar depois de
# decifrado. O tar em texto puro nunca sai do host. Aqui ficam os 14 dias mais recentes de cada
# instância, e um dia que faltou porque o computador estava desligado vem na próxima vez, enquanto
# o host o guardar.
#
# O endereço do host, a conta e a chave não ficam no repositório: vêm dos argumentos, que a tarefa
# agendada guarda. O que o host responde só vira nome de arquivo se tiver o formato do nome de um
# backup. O registro de cada execução vai para <Destino>\puxar.log.
#
# Com -Batimento, uma execução sem falha grava no host, nesse arquivo (relativo à pasta da conta), o
# momento em que terminou, pelo relógio do host. Quem vigia o host confere a idade dele: sem um
# batimento novo, a cópia falhou ou este computador ficou desligado.
param(
    [Parameter(Mandatory = $true)][string]$Servidor,
    [Parameter(Mandatory = $true)][string]$Chave,
    [Parameter(Mandatory = $true)][string]$Origem,
    [Parameter(Mandatory = $true)][string]$Destino,
    [string]$Batimento = '',
    [int]$Manter = 14,
    # Os programas do SSH. Os testes trocam por versões de mentira.
    [string]$Ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe",
    [string]$Scp = "$env:SystemRoot\System32\OpenSSH\scp.exe"
)
$ErrorActionPreference = 'Stop'

# O host e a pasta entram na linha de comando do host: só com caracteres que não mudam nada lá.
if ($Servidor -notmatch '^[A-Za-z0-9._-]+@[A-Za-z0-9._-]+$') { throw "servidor fora do formato conta@host: $Servidor" }
if ($Origem -notmatch '^[A-Za-z0-9._/-]+$' -or $Origem -match '(^|/)\.\.(/|$)') { throw "pasta de origem fora do formato: $Origem" }
# O batimento também: relativo à pasta da conta, sem começar por "-", que o mv leria como opção.
if ($Batimento -ne '' -and ($Batimento -cnotmatch '^[A-Za-z0-9][A-Za-z0-9._/-]*$' -or $Batimento -match '(^|/)\.\.(/|$)' -or $Batimento.EndsWith('/'))) {
    throw "arquivo de batimento fora do formato: $Batimento"
}
if ($Manter -lt 1) { throw 'manter precisa ser pelo menos 1' }

$opcoes = @('-i', $Chave, '-o', 'BatchMode=yes', '-o', 'IdentitiesOnly=yes', '-o', 'StrictHostKeyChecking=yes', '-o', 'ConnectTimeout=20')
New-Item -ItemType Directory -Force $Destino | Out-Null
$registro = Join-Path $Destino 'puxar.log'

function Write-Registro([string]$mensagem) {
    $linha = '{0} {1}' -f (Get-Date -Format s), $mensagem
    Add-Content -Path $registro -Value $linha -Encoding utf8
    Write-Output $linha
}

# Uma linha de .sha256 no formato do sha256sum, para o arquivo esperado. Devolve o hash ou nada.
function Read-LinhaDeHash([string]$arquivo, [string]$nome) {
    $linhas = @(Get-Content -LiteralPath $arquivo -Encoding utf8 | Where-Object { $_ -ne '' })
    if ($linhas.Count -ne 1) { return $null }
    if ($linhas[0] -cnotmatch '^([0-9a-f]{64})  (\S+)$') { return $null }
    if ($Matches[2] -cne $nome) { return $null }
    return $Matches[1]
}

# Traz um dia de uma instância para uma pasta provisória, confere e só então põe no lugar.
# O cifrado entra por último: um .tar.age na pasta quer dizer um dia completo.
function Copy-Dia([string]$instancia, [string]$dia) {
    $pasta = Join-Path $Destino $instancia
    New-Item -ItemType Directory -Force $pasta | Out-Null
    $provisoria = Join-Path $pasta '.puxando'
    if (Test-Path -LiteralPath $provisoria) { Remove-Item -LiteralPath $provisoria -Recurse -Force }
    New-Item -ItemType Directory -Force $provisoria | Out-Null
    try {
        $nomes = @("$dia.tar.age", "$dia.tar.age.sha256", "$dia.tar.sha256")
        foreach ($nome in $nomes) {
            & $Scp -q @opcoes "${Servidor}:$Origem/$instancia/$nome" (Join-Path $provisoria $nome)
            if ($LASTEXITCODE -ne 0) { throw "a copia de $instancia/$nome falhou (codigo $LASTEXITCODE)" }
        }
        $cifrado = Join-Path $provisoria "$dia.tar.age"
        $esperado = Read-LinhaDeHash (Join-Path $provisoria "$dia.tar.age.sha256") "$dia.tar.age"
        if (-not $esperado) { throw "o .sha256 do cifrado de $instancia/$dia nao tem o formato esperado" }
        if ($null -eq (Read-LinhaDeHash (Join-Path $provisoria "$dia.tar.sha256") "$dia.tar")) { throw "o .sha256 do tar de $instancia/$dia nao tem o formato esperado" }
        $obtido = (Get-FileHash -Algorithm SHA256 -LiteralPath $cifrado).Hash.ToLowerInvariant()
        if ($obtido -cne $esperado) { throw "o cifrado de $instancia/$dia chegou diferente do que o host conferiu" }
        foreach ($nome in @("$dia.tar.sha256", "$dia.tar.age.sha256", "$dia.tar.age")) {
            Move-Item -LiteralPath (Join-Path $provisoria $nome) -Destination (Join-Path $pasta $nome) -Force
        }
        Write-Registro ('ok {0}/{1}.tar.age, {2} bytes' -f $instancia, $dia, (Get-Item -LiteralPath (Join-Path $pasta "$dia.tar.age")).Length)
    } finally {
        if (Test-Path -LiteralPath $provisoria) { Remove-Item -LiteralPath $provisoria -Recurse -Force }
    }
}

$falhas = 0
try {
    $lista = & $Ssh @opcoes $Servidor "cd '$Origem' && { ls -1 */*.tar.age 2>/dev/null || true; }"
    if ($LASTEXITCODE -ne 0) { throw "o host nao respondeu a listagem (codigo $LASTEXITCODE)" }
    $dias = @{}
    foreach ($linha in @($lista)) {
        $texto = "$linha".Trim()
        if ($texto -eq '') { continue }
        # Com diferença entre maiúsculas e minúsculas: aqui, onde o sistema de arquivos não a faz,
        # UMA e uma seriam a mesma pasta.
        if ($texto -cnotmatch '^([a-z0-9-]+)/(awikabot-\d{8}T\d{6}Z)\.tar\.age$') {
            Write-Registro "ignorado, fora do formato: $texto"
            continue
        }
        if (-not $dias.ContainsKey($Matches[1])) { $dias[$Matches[1]] = New-Object System.Collections.Generic.List[string] }
        $dias[$Matches[1]].Add($Matches[2])
    }
    if ($dias.Count -eq 0) { throw 'nenhum backup cifrado no host' }

    foreach ($instancia in @($dias.Keys | Sort-Object)) {
        $pasta = Join-Path $Destino $instancia
        $recentes = @($dias[$instancia] | Sort-Object -Descending | Select-Object -First $Manter)
        # Do mais antigo para o mais novo, para o registro ficar em ordem.
        $faltam = @($recentes | Sort-Object | Where-Object { -not (Test-Path -LiteralPath (Join-Path $pasta "$_.tar.age")) })
        if ($faltam.Count -eq 0) { Write-Registro "$instancia`: nada novo (mais recente no host: $($recentes[0]))" }
        foreach ($dia in $faltam) {
            try { Copy-Dia $instancia $dia }
            catch { $falhas++; Write-Registro "ERRO $($_.Exception.Message)" }
        }
        # Os dias mais antigos que os MANTER mais recentes saem daqui com tudo o que têm.
        Get-ChildItem -LiteralPath $pasta -Filter 'awikabot-*.tar.age' -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -match '^awikabot-\d{8}T\d{6}Z\.tar\.age$' } |
            Sort-Object Name -Descending | Select-Object -Skip $Manter | ForEach-Object {
                $dia = $_.Name.Substring(0, $_.Name.Length - '.tar.age'.Length)
                foreach ($nome in @("$dia.tar.age", "$dia.tar.age.sha256", "$dia.tar.sha256")) {
                    Remove-Item -LiteralPath (Join-Path $pasta $nome) -Force -ErrorAction SilentlyContinue
                }
                Write-Registro "rotacao tirou $instancia/$dia"
            }
    }
} catch {
    Write-Registro "ERRO $($_.Exception.Message)"
    exit 1
}
if ($falhas -gt 0) { exit 1 }

# O batimento troca de nome só depois de escrito: quem o lê no host nunca vê um arquivo pela metade.
if ($Batimento -ne '') {
    $pastaDoBatimento = '.'
    if ($Batimento.Contains('/')) { $pastaDoBatimento = $Batimento.Substring(0, $Batimento.LastIndexOf('/')) }
    & $Ssh @opcoes $Servidor "umask 077 && mkdir -p '$pastaDoBatimento' && date +%s > '$Batimento.parcial' && mv -f '$Batimento.parcial' '$Batimento'"
    if ($LASTEXITCODE -ne 0) {
        Write-Registro "ERRO o batimento nao foi gravado no host (codigo $LASTEXITCODE)"
        exit 1
    }
    Write-Registro "batimento gravado no host: $Batimento"
}
exit 0
