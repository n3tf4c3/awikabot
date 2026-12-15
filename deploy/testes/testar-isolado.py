"""Testes Linux do backup sem Compose. Requer o bundle de pnpm server:build."""
import fcntl
import hashlib
import io
import os
import re
import shutil
import sqlite3
import subprocess
import tarfile
import tempfile
import unittest
from contextlib import closing
from pathlib import Path


DEPLOY = Path(__file__).resolve().parents[1]
SERVIDOR = DEPLOY.parent / "apps/server/dist/server.mjs"
BANCO = "awikabot.db"
CLAUDE = "sessoes-isoladas/claude-code/assinatura/aaaaaaaaaaaaaaaa/conversa/projeto/a.jsonl"
CODEX = "sessoes-isoladas/codex/chave/bbbbbbbbbbbbbbbb/cccccccccccccccc/2026/12/b.jsonl"
AGY = "sessoes-isoladas/antigravity/assinatura/aaaaaaaaaaaaaaaa/conversa/c.pb"
TRABALHO = "trabalho/amb-cccccccccccccccc/ação do bot.md"
LOGINS = ("acessos/claude-code", "acessos/codex/auth.json", "acessos/google/tokens.json", "codex/auth.json",
          "claude/.credentials.json", ".gemini/antigravity-cli/antigravity-oauth-token", "acessos/chave-antigravity")
SEGREDOS = (*LOGINS, "especialistas/ignorado", ".env")


def gravar(arquivo, texto):
    arquivo.parent.mkdir(parents=True, exist_ok=True)
    arquivo.write_text(texto)


def assinar(arquivo):
    resumo = hashlib.sha256(arquivo.read_bytes()).hexdigest()
    Path(str(arquivo) + ".sha256").write_text(f"{resumo}  {arquivo.name}\n")


class Isolado(unittest.TestCase):
    def setUp(self):
        pasta = tempfile.TemporaryDirectory(prefix="awika-isolado-")
        self.addCleanup(pasta.cleanup)
        self.raiz = Path(pasta.name).resolve()
        self.origem = self.raiz / "origem"
        self.destino = self.raiz / "restaurado"
        self.copias = self.raiz / "copias"
        self.sinal = self.raiz / "sinal"
        self.origem.mkdir()
        self.destino.mkdir()
        age = self.raiz / "age"
        shutil.copyfile(DEPLOY / "testes/age-de-mentira.sh", age)
        age.chmod(0o700)
        self.env = {"PATH": f"{self.raiz}:{os.environ['PATH']}", "AWIKA_DADOS": str(self.origem)}
        subprocess.run(["node", SERVIDOR, "dispositivos"], check=True, env=self.env)
        gravar(self.raiz / "chaves", "age1destinatarioficticio\n")
        for nome in SEGREDOS:
            gravar(self.origem / nome, "fora-da-copia")
        for nome in (CLAUDE, CODEX, AGY, TRABALHO):
            gravar(self.origem / nome, nome)

    def rodar(self, script, *argumentos, sucesso=True):
        resultado = subprocess.run(["sh", DEPLOY / script, *argumentos], env=self.env,
                                   capture_output=True, timeout=20)
        self.assertEqual(resultado.returncode == 0, sucesso, resultado.stderr.decode())
        self.assertNotIn(b"fora-da-copia", resultado.stdout + resultado.stderr)

    def copiar(self, sucesso=True):
        self.rodar("backup.sh", "--isolado", self.origem, self.copias, sucesso=sucesso)
        if sucesso:
            return next(self.copias.glob("*.tar"))
        self.assertFalse(self.copias.exists() and list(self.copias.iterdir()))

    def restaurar(self, arquivo, sucesso=False):
        self.rodar("restaurar.sh", "--isolado", self.destino, arquivo, sucesso=sucesso)
        self.assertEqual((self.destino / BANCO).is_file(), sucesso)
        self.assertFalse(list(self.destino.glob(".restaurando-*")))

    def diario(self, sucesso=True):
        self.rodar("backup-diario.sh", "--batimento", self.sinal, self.copias,
                   self.raiz / "chaves", "ensaio=podman:" + str(self.origem), sucesso=sucesso)

    def test_diario_e_restauracao(self):
        with closing(sqlite3.connect(self.origem / BANCO)) as db:
            db.executescript("""
                INSERT INTO dispositivos (id,nome,token_hash,criado_em) VALUES ('d','ensaio','ficticio',1);
                INSERT INTO bots (id,nome,instrucoes,criado_em,atualizado_em)
                  VALUES ('b','ensaio','',1,1);
                INSERT INTO ambientes (id,nome,criado_em,atualizado_em) VALUES ('a','ensaio',1,1);
                INSERT INTO rotinas (id,ambiente_id,bot_id,titulo,descricao,prioridade,frequencia,
                  hora,minuto,fuso,ligada,proximo_disparo,criada_em,atualizada_em)
                  VALUES ('r','a','b','ensaio','',1,'todo_dia',8,0,'UTC',1,12345,1,1);
            """)
        self.diario()
        self.assertTrue(self.sinal.read_text().strip().isdigit())
        arquivo = next((self.copias / "ensaio").glob("*.tar"))
        self.assertTrue(Path(str(arquivo) + ".age.sha256").is_file())
        self.assertNotIn(b"fora-da-copia", arquivo.read_bytes())
        with tarfile.open(arquivo) as tar:
            self.assertTrue(set(SEGREDOS).isdisjoint(tar.getnames()))
        for login in LOGINS:
            gravar(self.destino / login, "preservado")
        self.restaurar(arquivo, True)
        for login in LOGINS:
            self.assertEqual((self.destino / login).read_text(), "preservado")
        for nome in (CLAUDE, CODEX, AGY, TRABALHO):
            self.assertEqual((self.destino / nome).read_text(), nome)
        with closing(sqlite3.connect(self.destino / BANCO)) as db:
            self.assertIsNotNone(db.execute("SELECT revogado_em FROM dispositivos").fetchone()[0])
            self.assertEqual(db.execute("SELECT ligada, proximo_disparo FROM rotinas").fetchone(), (0, None))
        self.rodar("restaurar.sh", "--isolado", self.destino, arquivo, sucesso=False)
        self.assertEqual((self.destino / CLAUDE).read_text(), CLAUDE)

    def test_falha_nao_atualiza_batimento(self):
        gravar(self.sinal, "antes")
        gravar((self.origem / CLAUDE).with_name(".credentials.json"), "fora-da-copia")
        self.diario(False)
        self.assertEqual(self.sinal.read_text(), "antes")
        self.assertFalse(list(self.copias.rglob("*.tar*")))

    def test_recusa_login_do_antigravity_na_conversa(self):
        for nome in ("antigravity-oauth-token", "chave-antigravity", ".gemini"):
            arquivo = (self.origem / AGY).with_name(nome)
            gravar(arquivo, "fora-da-copia")
            self.copiar(False)
            arquivo.unlink()

    def test_recusa_links_e_fifo(self):
        alvo = (self.origem / CODEX).parent / "entrada"
        login = self.origem / "codex/auth.json"
        for criar in (lambda: alvo.symlink_to(login), lambda: alvo.hardlink_to(login),
                      lambda: alvo.symlink_to(login.parent), lambda: os.mkfifo(alvo)):
            criar()
            self.copiar(False)
            alvo.unlink()
        (self.origem / "trabalho").rename(self.origem / "antes")
        (self.origem / "trabalho").symlink_to(self.origem / "antes")
        self.copiar(False)

    def test_recusa_origem_incompleta(self):
        (self.origem / BANCO).unlink()
        self.copiar(False)
        self.assertFalse((self.origem / BANCO).exists())
        (self.origem / BANCO).touch()
        self.copiar(False)
        self.assertEqual((self.origem / BANCO).stat().st_size, 0)

    def test_sessoes_ausentes(self):
        (self.origem / "sessoes-isoladas").rename(self.origem / "fora")
        with closing(sqlite3.connect(self.origem / BANCO)) as db:
            db.executescript("""
                INSERT INTO bots (id,nome,instrucoes,sessao_motor,criado_em,atualizado_em)
                  VALUES ('b','ensaio','','sessao',1,1);
            """)
            self.copiar(False)
            db.executescript("UPDATE bots SET sessao_motor = NULL")
        self.restaurar(self.copiar(), True)
        self.assertEqual(list((self.destino / "sessoes-isoladas").iterdir()), [])

    def test_recusa_destino_dentro_da_origem(self):
        self.copias = self.origem / "trabalho" / "copia"
        self.copiar(False)
        self.assertFalse(self.copias.exists())

    def test_recusa_turno_em_andamento(self):
        with closing(sqlite3.connect(self.origem / BANCO)) as db:
            db.executescript("""
                INSERT INTO bots (id,nome,instrucoes,criado_em,atualizado_em)
                  VALUES ('b','ensaio','',1,1);
                INSERT INTO mensagens (id,bot_id,seq,papel,texto,estado,criada_em)
                  VALUES ('m','b',1,'bot','','em_andamento',1);
            """)
        self.copiar(False)

    def test_trava_e_destino_ocupado(self):
        arquivo = self.copiar()
        fd = os.open(self.destino, os.O_DIRECTORY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            self.restaurar(arquivo)
        finally:
            os.close(fd)
        for nome in ("vigia.pid", BANCO + "-wal", "sessoes-isoladas", "trabalho"):
            gravar(self.destino / nome, "preservado")
            self.restaurar(arquivo)
            self.assertEqual((self.destino / nome).read_text(), "preservado")
            (self.destino / nome).unlink()
        self.restaurar(arquivo, True)

    def test_recusa_arquivo_trocado_ou_cortado(self):
        arquivo = self.copiar()
        soma = Path(str(arquivo) + ".sha256")
        soma.unlink()
        self.restaurar(arquivo)
        gravar(soma, "0" * 64 + "  outro.tar\n")
        self.restaurar(arquivo)
        with tarfile.open(arquivo) as tar:
            tar.getmembers()
            fim = tar.offset
        arquivo.write_bytes(arquivo.read_bytes()[:fim])
        assinar(arquivo)
        self.restaurar(arquivo)

    def test_recusa_entradas_inesperadas_mesmo_com_hash_correto(self):
        original = self.copiar()
        ruim = self.raiz / "ruim.tar"
        for nome in (*SEGREDOS, "trabalho/../fora", "trabalho//arquivo", CLAUDE, BANCO,
                     "sessoes-isoladas/codex/auth.json", "trabalho/link", "trabalho/fifo"):
            with self.subTest(nome=nome):
                shutil.copyfile(original, ruim)
                with tarfile.open(ruim, "a") as tar:
                    item = tarfile.TarInfo(nome)
                    if nome.endswith("link"):
                        item.type, item.linkname = tarfile.SYMTYPE, "../fora"
                    if nome.endswith("fifo"):
                        item.type = tarfile.FIFOTYPE
                    tar.addfile(item, io.BytesIO())
                assinar(ruim)
                self.restaurar(ruim)
                self.assertEqual(list(self.destino.iterdir()), [])

    def test_recusa_banco_invalido(self):
        ruim = self.raiz / "ruim.tar"
        with tarfile.open(ruim, "w") as tar:
            tar.add(self.origem / "sessoes-isoladas", arcname="sessoes-isoladas")
            tar.add(self.origem / TRABALHO, arcname=BANCO)
        assinar(ruim)
        self.restaurar(ruim)
        self.assertEqual(list(self.destino.iterdir()), [])

    def test_migrar_compose_e_restaurar_isolado(self):
        compose_dir = self.raiz / "compose"
        compose_dir.mkdir()
        db_origem = compose_dir / BANCO
        shutil.copyfile(self.origem / BANCO, db_origem)
        with closing(sqlite3.connect(db_origem)) as db:
            db.executescript("""
                INSERT INTO dispositivos (id,nome,token_hash,criado_em) VALUES ('disp1','PC','hash1',1);
                INSERT INTO bots (id,nome,instrucoes,motor,sessao_motor,criado_em,atualizado_em)
                  VALUES ('botclaude0000001','Claude','', 'claude-code', '11111111-1111-1111-1111-111111111111', 1, 1);
                INSERT INTO bots (id,nome,instrucoes,motor,sessao_motor,criado_em,atualizado_em)
                  VALUES ('botcodex00000001','Codex','', 'codex', '22222222-2222-2222-2222-222222222222', 1, 1);
                INSERT INTO ambientes (id,nome,criado_em,atualizado_em) VALUES ('amb0000000000001','Proj',1,1);
                INSERT INTO tarefas (id,ambiente_id,bot_id,titulo,descricao,prioridade,coluna,sessao_motor,criada_em,atualizada_em)
                  VALUES ('tar0000000000001','amb0000000000001','botclaude0000001','T','',1,'concluida','33333333-3333-3333-3333-333333333333',1,1);
                INSERT INTO rotinas (id,ambiente_id,bot_id,titulo,descricao,prioridade,frequencia,
                  hora,minuto,fuso,ligada,proximo_disparo,criada_em,atualizada_em)
                  VALUES ('rot1','amb0000000000001','botclaude0000001','R','',1,'todo_dia',8,0,'UTC',1,12345,1,1);
            """)
        arvore = compose_dir / "arvore"
        gravar(arvore / "trabalho/amb-amb0000000000001/nota.txt", "trabalho-ok")
        gravar(arvore / "claude/projects/-data-trabalho-botclaude0000001/11111111-1111-1111-1111-111111111111.jsonl", "conv-claude")
        gravar(arvore / "claude/projects/-data-trabalho-amb-amb0000000000001/33333333-3333-3333-3333-333333333333.jsonl", "tar-claude")
        gravar(arvore / "claude/projects/-data-decisor/99999999-9999-9999-9999-999999999999.jsonl", "juiz-orfao")
        gravar(arvore / "codex/sessions/2026/12/14/rollout-2026-12-14-22222222-2222-2222-2222-222222222222.jsonl", "conv-codex")
        shutil.copyfile(db_origem, arvore / BANCO)

        compose_tar = compose_dir / "compose.tar"
        with tarfile.open(compose_tar, "w:") as tar:
            for nome in (BANCO, "trabalho", "claude/projects", "codex/sessions"):
                tar.add(arvore / nome, arcname=nome)
        assinar(compose_tar)

        migrado_tar = compose_dir / "migrado.tar"
        self.rodar("migrar-isolado.sh", compose_tar, migrado_tar, f"--dados={self.destino}", sucesso=True)
        self.assertTrue(migrado_tar.is_file())
        self.assertTrue(Path(str(migrado_tar) + ".sha256").is_file())

        # Restaura o tar migrado usando o fluxo real de restaurar.sh --isolado.
        self.restaurar(migrado_tar, True)
        slug_conv = re.sub(r"[^a-zA-Z0-9-]", "-", str(self.destino / "trabalho/botclaude0000001"))
        slug_tar = re.sub(r"[^a-zA-Z0-9-]", "-", str(self.destino / "trabalho/amb-amb0000000000001"))
        self.assertEqual(
            (self.destino / "sessoes-isoladas/claude-code/assinatura/botclaude0000001/conversa" / slug_conv / "11111111-1111-1111-1111-111111111111.jsonl").read_text(),
            "conv-claude",
        )
        self.assertEqual(
            (self.destino / "sessoes-isoladas/claude-code/assinatura/botclaude0000001/tar0000000000001" / slug_tar / "33333333-3333-3333-3333-333333333333.jsonl").read_text(),
            "tar-claude",
        )
        self.assertEqual(
            (self.destino / "sessoes-isoladas/codex/assinatura/botcodex00000001/conversa/2026/12/14/rollout-2026-12-14-22222222-2222-2222-2222-222222222222.jsonl").read_text(),
            "conv-codex",
        )
        self.assertEqual((self.destino / "trabalho/amb-amb0000000000001/nota.txt").read_text(), "trabalho-ok")
        with closing(sqlite3.connect(self.destino / BANCO)) as db:
            self.assertIsNotNone(db.execute("SELECT revogado_em FROM dispositivos").fetchone()[0])
            self.assertEqual(db.execute("SELECT ligada, proximo_disparo FROM rotinas").fetchone(), (0, None))


if __name__ == "__main__":
    unittest.main()
