# Executar com pnpm desktop:cache. So -Limpar remove arquivos.
[CmdletBinding(SupportsShouldProcess)]
param(
    [switch]$Limpar,
    [switch]$Resumo,
    [ValidateRange(1, 3650)][int]$Dias = 7
)
$ErrorActionPreference = 'Stop'
if ($Resumo -and $Limpar) { throw 'O resumo e somente leitura.' }
$limite = [DateTime]::UtcNow.AddDays(-$Dias)
$desktop = Join-Path (Split-Path -Parent $PSScriptRoot) 'apps\desktop'
$debug = Join-Path $desktop 'target\debug'
$deps = Join-Path $debug 'deps'
$marcas = Join-Path $debug '.fingerprint'
$reparse = [IO.FileAttributes]::ReparsePoint

# A raiz vem do proprio script. Nenhum caminho lido de um arquivo do Cargo vira alvo.
function Assert-Destino {
    for ($p = [IO.DirectoryInfo]$deps; $null -ne $p; $p = $p.Parent) {
        if (-not $p.Exists -or ($p.Attributes -band $reparse)) { throw "Diretorio ausente ou redirecionado: $p" }
    }
    $fp = Get-Item -LiteralPath $marcas -Force
    if (-not $fp.PSIsContainer -or ($fp.Attributes -band $reparse)) { throw 'Pasta de marcas redirecionada.' }
    $tag = Join-Path $desktop 'target\CACHEDIR.TAG'
    if ((Get-Content -LiteralPath $tag -TotalCount 1) -cne 'Signature: 8a477f597d28d172789f06886806bc55') {
        throw 'Pasta target sem a assinatura de cache.'
    }
}

# Para o aviso de tamanho, soma os comprimentos dos arquivos. Nunca segue juncoes.
function Get-TamanhoDebug([IO.DirectoryInfo]$pasta) {
    [long]$bytes = 0
    foreach ($entrada in $pasta.EnumerateFileSystemInfos()) {
        if ($entrada.Attributes -band $reparse) { continue }
        if ($entrada -is [IO.DirectoryInfo]) { $bytes += Get-TamanhoDebug $entrada }
        else { $bytes += $entrada.Length }
    }
    return $bytes
}

function Get-VersaoCliente([string]$hash) {
    $d = Join-Path $deps "awikabot_cliente-$hash.d"
    if (![IO.File]::Exists($d) -or ([IO.File]::GetAttributes($d) -band $reparse)) { return }
    $linha = [IO.File]::ReadLines($d) | Where-Object { $_ -cmatch '^# env-dep:CARGO_PKG_VERSION=\d+\.\d+\.\d+$' }
    if ($linha -is [string]) { return [version]($linha.Split('=')[1]) }
}

# O Cargo grava o identificador da dependencia em decimal no JSON e em bytes
# hexadecimais (little endian) no arquivo de mesmo nome sem extensao.
function Get-Marcas {
    foreach ($pasta in ([IO.DirectoryInfo]$marcas).EnumerateDirectories()) {
        if (($pasta.Attributes -band $reparse) -or $pasta.Name -cnotmatch '^([\w-]+)-([0-9a-f]{16})$') { continue }
        $pacote = $Matches[1]
        $hash = $Matches[2]
        $json = @($pasta.EnumerateFiles('*.json'))
        if ($json.Count -ne 1 -or ($json[0].Attributes -band $reparse)) { continue }
        $tipo = $json[0].BaseName
        if ($tipo -cnotmatch '^(lib|test-lib|test-bin|test-integration-test)-([a-zA-Z0-9_]+)$') { continue }
        $classe = $Matches[1]
        $nome = $Matches[2]
        $local = $pacote -in 'awikabot-cliente','awikabot-desktop'
        if (!$local -and $classe -ne 'lib') { continue }
        $selo = Join-Path $pasta.FullName $tipo
        if (![IO.File]::Exists($selo) -or ([IO.File]::GetAttributes($selo) -band $reparse)) { continue }
        $id = [IO.File]::ReadAllText($selo).Trim()
        if ($id -cnotmatch '^[a-f0-9]{16}$') { continue }
        $dados = [IO.File]::ReadAllText($json[0].FullName) | ConvertFrom-Json
        if ($dados.rustflags -isnot [array]) { continue }
        $crt = ($dados.rustflags.Count -eq 2 -and $dados.rustflags[0] -ceq '-C' -and $dados.rustflags[1] -ceq 'target-feature=+crt-static')
        if (!$crt -and $dados.rustflags.Count) { continue }
        $campos = @($dados.rustc, $dados.profile, $dados.target, $dados.path, $dados.config, $dados.compile_kind, $dados.features)
        if ($campos -contains $null) { continue }
        $chave = (@($pacote, $tipo) + $campos) -join '|'
        $versao = $null
        $cliente = $null
        if ($local) {
            if ($tipo -ceq 'lib-awikabot_cliente') {
                $versao = Get-VersaoCliente $hash
            } else {
                if ($tipo -cnotin 'test-lib-awikabot_cliente','test-bin-awikabot','test-integration-test-contrato',
                    'test-integration-test-fluxo','test-integration-test-atualizacao') { continue }
                $ids = @($dados.deps | Where-Object { $_[1] -ceq 'awikabot_cliente' } | ForEach-Object { [uint64]$_[3] } | Sort-Object -Unique)
                if ($ids.Count -ne 1) { continue }
                $cliente = [BitConverter]::ToString([BitConverter]::GetBytes([uint64]$ids[0])).Replace('-', '').ToLowerInvariant()
            }
        }
        # Lista fechada de nomes simples. Nunca apagar os .d, .o ou as marcas.
        $base = "$nome-$hash"
        $nomes = if ($classe -ne 'lib') { "$base.exe"; "$base.pdb" }
                 elseif ($local) { "lib$base.rlib"; "lib$base.rmeta" }
                 else { "lib$base.rlib"; "lib$base.rmeta"; "$base.dll"; "$base.pdb" }
        [pscustomobject]@{
            Chave = $chave; Id = $id; Cliente = $cliente; Versao = $versao
            Local = $local; Crt = $crt; Nomes = $nomes
        }
    }
}

function Get-Candidatos {
    $registros = @(Get-Marcas)
    $versoes = @{}
    $atuais = @{}
    foreach ($r in $registros) {
        if ($r.Versao) {
            if ($versoes.ContainsKey($r.Id) -and $versoes[$r.Id] -ne $r.Versao) { throw 'Marca de versao ambigua.' }
            $versoes[$r.Id] = $r.Versao
        }
    }
    foreach ($r in $registros) {
        if ($r.Cliente) { $r.Versao = $versoes[$r.Cliente] }
        if (!$r.Crt -or ($r.Local -and $r.Versao -ne $versaoAtual)) { continue }
        # Todas as extensoes do grupo antigo devem ter um unico par atual.
        $presentes = @($r.Nomes | Where-Object {
            $arquivos.ContainsKey($_) -and $arquivos[$_].Length -gt 0 -and !($arquivos[$_].Attributes -band $reparse)
        })
        if ($presentes.Count) {
            $extensoes = @($presentes | ForEach-Object { [IO.Path]::GetExtension($_) })
            $atuais[$r.Chave + '|' + ($extensoes -join ',')] = $true
        }
    }
    foreach ($r in $registros) {
        if ($r.Local) {
            if (!$r.Versao -or $r.Versao -ge $versaoAtual) { continue }
            $motivo = "desktop $($r.Versao)"
        } elseif (!$r.Crt) {
            $motivo = 'dependencia sem crt-static'
        } else { continue }
        $grupo = @($r.Nomes | Where-Object { $arquivos.ContainsKey($_) })
        if (!$grupo.Count) { continue }
        $extensoes = @($grupo | ForEach-Object { [IO.Path]::GetExtension($_) })
        if (!$atuais.ContainsKey($r.Chave + '|' + ($extensoes -join ','))) { continue }
        $itens = @($grupo | ForEach-Object { $arquivos[$_] })
        if ($itens | Where-Object { $_.LastWriteTimeUtc -ge $limite -or $_.LinkType -or ($_.Attributes -band $reparse) }) {
            continue
        }
        foreach ($item in $itens) { [pscustomobject]@{ Arquivo = $item; Motivo = $motivo } }
    }
}

if (!(Test-Path -LiteralPath $deps -PathType Container)) { 'Sem build de debug.'; return }
Assert-Destino
$manifesto = Get-Content -LiteralPath (Join-Path $desktop 'Cargo.toml') -Raw
if ($manifesto -cnotmatch '(?ms)^\[workspace\.package\][^\[]*?^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Versao do desktop desconhecida.' }
$versaoAtual = [version]$Matches[1]
$config = Get-Content -LiteralPath (Join-Path $desktop '.cargo\config.toml') -Raw
if ($config -cnotmatch '(?m)^\[target\.x86_64-pc-windows-msvc\]\s+rustflags\s*=\s*\["-C",\s*"target-feature=\+crt-static"\]\s*$') {
    throw 'Configuracao do Windows diferente da esperada.'
}

$trava = $null
try {
    if ($Limpar -and !$WhatIfPreference) {
        if (Get-Process -Name cargo,rustc -ErrorAction SilentlyContinue) { throw 'Cargo ou rustc em atividade.' }
        $lock = Get-Item -LiteralPath (Join-Path $debug '.cargo-build-lock') -Force
        if ($lock.LinkType -or ($lock.Attributes -band $reparse)) { throw 'Trava redirecionada.' }
        $trava = [IO.File]::Open($lock.FullName, 'Open', 'Read', 'None')
    }
    $arquivos = @{}
    foreach ($item in Get-ChildItem -LiteralPath $deps -File -Force) {
        $arquivos[$item.Name] = $item
    }
    $lista = @(Get-Candidatos)
    $bytes = ($lista | ForEach-Object { $_.Arquivo.Length } | Measure-Object -Sum).Sum
    $tamanho = Get-TamanhoDebug ([IO.DirectoryInfo]$debug)
    "Debug (tamanho aparente): {0:N2} GB." -f ($tamanho / 1e9)
    if ($tamanho -ge 12e9) { 'Debug atingiu 12 GB. Confira os candidatos com pnpm desktop:cache.' }
    if (!$Resumo) {
        foreach ($alvo in $lista) { "$($alvo.Arquivo.Name)  $($alvo.Arquivo.Length) bytes  $($alvo.Motivo)" }
    }
    "Desktop $versaoAtual. $($lista.Count) arquivos candidatos com mais de $Dias dias. {0:N2} MB." -f ($bytes / 1e6)
    if (!$Limpar -or !$lista.Count) { return }
    if (!$PSCmdlet.ShouldProcess($deps, "Remover $($lista.Count) arquivos antigos")) { return }
    Assert-Destino
    foreach ($alvo in $lista) {
        $antes = $alvo.Arquivo
        $agora = Get-Item -LiteralPath $antes.FullName -Force
        if ($agora.DirectoryName -cne $deps -or $agora.PSIsContainer -or $agora.LinkType -or
            ($agora.Attributes -band $reparse) -or $agora.LastWriteTimeUtc -ne $antes.LastWriteTimeUtc -or
            $agora.Length -ne $antes.Length) { throw "Arquivo alterado: $($antes.Name)" }
        Remove-Item -LiteralPath $agora.FullName -ErrorAction Stop
    }
    "$($lista.Count) arquivos removidos."
} finally {
    if ($trava) { $trava.Dispose() }
}
