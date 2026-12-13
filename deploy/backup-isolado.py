"""Backup do servidor Linux que executa os turnos com Podman rootless."""
import ctypes
import fcntl
import hashlib
import os
import re
import shutil
import sqlite3
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
from contextlib import closing
from pathlib import Path


SERVIDOR = Path(__file__).resolve().parents[1] / "apps/server/dist/server.mjs"
BANCO = "awikabot.db"
SESSOES = "sessoes-isoladas"
PASTAS = ("trabalho", SESSOES)
AT_FDCWD = -100
RENAME_NOREPLACE = 1


class Recusa(Exception):
    pass


def exigir(condicao, mensagem):
    if not condicao:
        raise Recusa(mensagem)


def comando(dados, nome, *argumentos):
    resultado = subprocess.run(
        ["node", SERVIDOR, nome, *argumentos],
        env={"PATH": os.environ["PATH"], "AWIKA_DADOS": str(dados)},
        stdin=subprocess.DEVNULL, capture_output=True, check=False,
    )
    exigir(resultado.returncode == 0, f"Falhou o comando {nome} do servidor.")
    return resultado.stdout


# Mesma lista para a criação e a leitura. Nunca abrir as raízes de login.
# Os perfis em especialistas/ são reconstruídos pelo servidor a partir do banco.
def conferir_nome(nome, pasta):
    partes = nome.split("/")
    raiz = partes[0]
    seguro = all(
        p not in ("", ".", "..", "auth.json", ".credentials.json", "antigravity-oauth-token",
                  ".gemini", "chave-antigravity", "acessos")
        and not re.search(r"[\x00-\x1f\\]", p)
        for p in partes
    )
    exigir(seguro and raiz in PASTAS and (pasta or len(partes) > 1),
           "Entrada fora do escopo do backup.")
    if raiz == SESSOES:
        exigir((len(partes) < 2 or partes[1] in ("claude-code", "codex", "antigravity"))
               and (len(partes) < 3 or partes[2] in ("assinatura", "chave"))
               and all(p.isascii() and p.isalnum() for p in partes[3:5])
               and (pasta or len(partes) > 5), "Estrutura de sessão desconhecida.")


def regular(info):
    return stat.S_ISREG(info.st_mode) and info.st_nlink == 1


def medida(info):
    return (info.st_dev, info.st_ino, info.st_mode, info.st_size, info.st_mtime_ns, info.st_ctime_ns)


def propagar(erro):
    raise erro


def inventario(dados, tar=None):
    itens = {}
    # Abrir cada arquivo pelo descritor do diretório impede seguir um ancestral
    # trocado por um link entre a listagem e a leitura.
    for caminho, pastas, arquivos, fd in os.fwalk(dados, onerror=propagar, follow_symlinks=False):
        prefixo = Path(caminho).relative_to(dados)
        if not prefixo.parts:
            pastas[:] = [p for p in pastas if p in PASTAS]
            exigir(not set(arquivos).intersection(PASTAS), "Raiz do backup inválida.")
            arquivos = []
        for filho in pastas + arquivos:
            nome = str(prefixo / filho)
            pasta = filho in pastas
            conferir_nome(nome, pasta)
            info = os.stat(filho, dir_fd=fd, follow_symlinks=False)
            exigir(stat.S_ISDIR(info.st_mode) if pasta else regular(info),
                   "Link ou arquivo especial no backup.")
            itens[nome] = medida(info)
            if tar is None:
                continue
            entrada = tarfile.TarInfo(nome)
            entrada.mtime = int(info.st_mtime)
            if pasta:
                entrada.type = tarfile.DIRTYPE
                entrada.mode = 0o700
                tar.addfile(entrada)
            else:
                entrada.size = info.st_size
                entrada.mode = 0o700 if info.st_mode & stat.S_IXUSR else 0o600
                arquivo = os.open(filho, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd)
                with os.fdopen(arquivo, "rb") as origem:
                    atual = os.fstat(arquivo)
                    exigir(regular(atual) and medida(atual) == itens[nome], "Arquivo alterado.")
                    tar.addfile(entrada, origem)
    return itens


def sha(arquivo):
    resumo = hashlib.sha256()
    for bloco in iter(lambda: arquivo.read(1024 * 1024), b""):
        resumo.update(bloco)
    return resumo.hexdigest()


# Lê os membros em ordem, sem extractall, links nem metadados de dono do tar.
# Só cria uma entrada se o diretório pai já veio como diretório nesta cópia.
def ler_tar(arquivo, area=None):
    arquivo.seek(0)
    vistos = {}
    banco = None
    with tarfile.open(fileobj=arquivo, mode="r:") as tar:
        for item in tar:
            nome = item.name
            exigir(nome not in vistos and item.type in (tarfile.REGTYPE, tarfile.DIRTYPE)
                   and not item.linkname and not item.sparse and item.size >= 0
                   and (not item.isdir() or not item.size), "Tipo ou entrada repetida no arquivo.")
            if nome == BANCO:
                exigir(item.isfile(), "Banco inválido.")
                with tar.extractfile(item) as origem:
                    banco = sha(origem)
            else:
                conferir_nome(nome, item.isdir())
                pai = nome.rpartition("/")[0]
                exigir(not pai or vistos.get(pai), "Diretório pai ausente.")
            vistos[nome] = item.isdir()
            if area is None:
                continue
            destino = area / nome
            if item.isdir():
                destino.mkdir()
            else:
                with tar.extractfile(item) as origem, destino.open("xb") as saida:
                    shutil.copyfileobj(origem, saida)
                if item.mode & stat.S_IXUSR:
                    destino.chmod(0o700)
        arquivo.seek(tar.offset)
        fim = arquivo.read(1024)
        exigir(fim == bytes(1024) and not any(any(b) for b in iter(lambda: arquivo.read(65536), b"")),
               "Fim do tar inválido.")
    exigir(banco and SESSOES in vistos, "Faltou o banco ou a raiz das sessões isoladas.")
    return banco, set(vistos)


def backup(dados, destino):
    info = (dados / BANCO).lstat()
    exigir(regular(info) and info.st_size > 0, "Banco de origem inválido.")
    exigir(not destino.resolve().is_relative_to(dados), "Guarde o backup fora dos dados.")
    destino.mkdir(parents=True, exist_ok=True)
    nome = time.strftime("awikabot-%Y%m%dT%H%M%SZ.tar", time.gmtime())
    with tempfile.TemporaryDirectory(dir=destino, prefix=".backup-") as pasta:
        area = Path(pasta)
        antes = inventario(dados)
        relato = comando(dados, "backup", area / BANCO)
        resumo = re.search(rb"sha256 ([a-f0-9]{64})\b", relato)
        exigir(resumo, "Faltou o hash do banco.")
        with closing(sqlite3.connect((area / BANCO).as_uri() + "?mode=ro", uri=True)) as db:
            exigir(not db.execute("SELECT 1 FROM mensagens WHERE estado='em_andamento' LIMIT 1").fetchone(),
                   "Turno em andamento. Repita o backup em um intervalo livre.")
            if SESSOES not in antes:
                exigir(not db.execute("SELECT 1 FROM bots WHERE sessao_motor IS NOT NULL "
                                       "UNION ALL SELECT 1 FROM tarefas WHERE sessao_motor IS NOT NULL LIMIT 1").fetchone(),
                       "Há sessões no banco, mas a raiz de sessões isoladas não existe.")
        with tarfile.open(area / nome, "x:") as tar:
            tar.add(area / BANCO, arcname=BANCO)
            durante = inventario(dados, tar)
            if SESSOES not in durante:
                vazia = tarfile.TarInfo(SESSOES)
                vazia.type, vazia.mode = tarfile.DIRTYPE, 0o700
                tar.addfile(vazia)
        exigir(antes == durante == inventario(dados), "A origem mudou durante o backup. Repita a cópia.")
        with (area / nome).open("rb") as arquivo:
            banco, membros = ler_tar(arquivo)
            exigir(banco == resumo[1].decode() and membros == set(antes) | {BANCO, SESSOES},
                   "Cópia incompleta.")
            arquivo.seek(0)
            digest = sha(arquivo)
        soma = nome + ".sha256"
        (area / soma).write_text(f"{digest}  {nome}\n", encoding="ascii")
        os.link(area / soma, destino / soma)
        try:
            os.link(area / nome, destino / nome)
        except OSError:
            (destino / soma).unlink()
            raise
    print(f"Backup isolado gravado em {destino / nome}")


def livre(dados):
    ocupados = (*PASTAS, BANCO, BANCO + "-wal", BANCO + "-shm", BANCO + "-journal",
                "vigia.pid", "especialistas")
    exigir(not any(os.path.lexists(dados / nome) for nome in ocupados),
           "Pare o servidor e use uma pasta sem dados.")


def promover(area, dados):
    # Linux RENAME_NOREPLACE também recusa um destino criado depois da conferência.
    renomear = ctypes.CDLL(None, use_errno=True).renameat2

    def mover(origem, destino):
        if renomear(AT_FDCWD, os.fsencode(origem), AT_FDCWD, os.fsencode(destino), RENAME_NOREPLACE):
            raise OSError(ctypes.get_errno(), "Falha na troca de diretório.")

    feitos = []
    try:
        for nome in (*PASTAS, BANCO):
            if nome == BANCO or (area / nome).exists():
                mover(area / nome, dados / nome)
                feitos.append(nome)
    except OSError:
        for nome in reversed(feitos):
            mover(dados / nome, area / nome)
        raise


def restaurar(dados, caminho):
    exigir(regular(caminho.lstat()), "Arquivo de backup inválido.")
    with caminho.open("rb") as arquivo:
        with Path(str(caminho) + ".sha256").open("rb") as soma:
            linha = re.fullmatch(rb"([a-f0-9]{64})  [^\r\n]+\n?", soma.read(4096))
            exigir(linha and not soma.read(1) and sha(arquivo) == linha[1].decode(), "SHA-256 inválido.")
        ler_tar(arquivo)
        livre(dados)
        with tempfile.TemporaryDirectory(dir=dados, prefix=".restaurando-") as pasta:
            area = Path(pasta)
            ler_tar(arquivo, area)
            arquivo.seek(0)
            exigir(sha(arquivo) == linha[1].decode(), "O arquivo mudou durante a restauração.")
            comando(area, "conferir-banco", area / BANCO)
            comando(area, "revogar-todos")
            comando(area, "desligar-rotinas")
            comando(area, "conferir-banco", area / BANCO)
            livre(dados)
            promover(area, dados)
    print("Backup isolado restaurado. Pareie de novo e confira as rotinas desligadas.")


def executar(acao, origem, alvo):
    dados = Path(origem)
    exigir(sys.platform == "linux" and dados.is_absolute() and dados.resolve(strict=True) == dados
           and dados != Path("/") and not dados.is_relative_to("/data") and dados.is_dir(),
           "Informe a pasta absoluta de dados do servidor Linux, sem links.")
    exigir(SERVIDOR.is_file(), "Gere o servidor com pnpm server:build.")
    os.umask(0o077)
    fd = os.open(dados, os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        {"backup": backup, "restaurar": restaurar}[acao](dados, Path(alvo).absolute())
    finally:
        os.close(fd)


if __name__ == "__main__":
    try:
        executar(*sys.argv[1:])
    except Recusa as erro:
        sys.exit(str(erro))
    except BlockingIOError:
        sys.exit("Já há um backup ou restauração em andamento.")
    except (OSError, tarfile.TarError, sqlite3.Error, ValueError, EOFError) as erro:
        sys.exit(f"Falha no backup ou restauração isolada ({type(erro).__name__}).")
