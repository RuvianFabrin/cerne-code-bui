"""Junta as licenças de tudo o que vai dentro do programa. Uso: cargo metadata … | licencas.py <raiz do projeto>"""
import json, pathlib, re, sys

dados = json.load(sys.stdin)
raiz = pathlib.Path(sys.argv[1])
pacotes = {p["id"]: p for p in dados["packages"]}
nos = {n["id"]: n for n in dados["resolve"]["nodes"]}
eu = dados["resolve"]["root"]
usados, fila = set(), [eu]
while fila:
    n = fila.pop()
    if n in usados:
        continue
    usados.add(n)
    # o que só serve para testar ou compilar não vai no programa
    fila += [d["pkg"] for d in nos[n]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
textos, sem = {}, []
nome = re.compile(r"^(licen[cs]e|copying|notice|unlicense|ofl)", re.I)
for p in sorted((pacotes[i] for i in usados - {eu}), key=lambda p: p["name"]):
    pasta = pathlib.Path(p["manifest_path"]).parent
    titulo = f'{p["name"]} {p["version"]} ({p["license"] or "ver o texto"})'
    achados = sorted({a for g in ("*", "LICENSES/*", "csrc/*", "csrc/*/LICENSE*") for a in pasta.glob(g) if a.is_file() and (nome.match(a.name) or a.parent.name == "LICENSES")})
    for a in achados:
        textos.setdefault(a.read_text(errors="replace").strip(), []).append(titulo)
    if not achados:
        sem.append(f'{titulo} — {p["repository"] or ""}')
for a in sorted((raiz / "fontes").glob("*-OFL.txt")):
    textos.setdefault(a.read_text().strip(), []).append(f'Fonte {a.name.removesuffix("-OFL.txt")}')
print("Cerne Code BUI: GPL-3.0-or-later (arquivo LICENSE). Ele inclui o que está abaixo.\n")
if sem:
    print("Sem arquivo de licença no pacote; vale a indicada por quem o publicou:\n")
    print("\n".join(f"- {s}" for s in sem), "\n")
for t, quem in textos.items():
    print("=" * 100, *(f"- {q}" for q in dict.fromkeys(quem)), "=" * 100, "", t, "", sep="\n")
