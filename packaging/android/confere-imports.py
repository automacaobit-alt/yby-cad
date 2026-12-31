"""Confere o que o programa do navegador pede de fora, antes de adapta-lo.

So o wasm-bindgen pode pedir algo. Um pedido a "env" e uma funcao em C que ninguem forneceu: o
programa compila, mas nao abre ("Failed to resolve module specifier"), e isso so aparecia no celular
simulado, horas depois.

Uso: python -I confere-imports.py programa.wasm
"""

import sys
from pathlib import Path


def numero(dados, i):
    valor = passo = 0
    while True:
        parte = dados[i]
        i += 1
        valor |= (parte & 0x7F) << passo
        if parte < 0x80:
            return valor, i
        passo += 7


def texto(dados, i):
    tamanho, i = numero(dados, i)
    return dados[i : i + tamanho].decode("utf-8", "replace"), i + tamanho


def limites(dados, i):
    tipo, i = numero(dados, i)
    _, i = numero(dados, i)
    if tipo & 1:
        _, i = numero(dados, i)
    return i


def imports(dados):
    if dados[:4] != b"\0asm":
        raise SystemExit("nao e um programa wasm")
    i = 8
    while i < len(dados):
        secao = dados[i]
        tamanho, i = numero(dados, i + 1)
        if secao != 2:
            i += tamanho
            continue
        quantos, i = numero(dados, i)
        for _ in range(quantos):
            modulo, i = texto(dados, i)
            nome, i = texto(dados, i)
            tipo = dados[i]
            i += 1
            if tipo == 0:
                _, i = numero(dados, i)
            elif tipo == 1:
                i = limites(dados, i + 1)
            elif tipo == 2:
                i = limites(dados, i)
            elif tipo == 3:
                i += 2
            else:
                raise SystemExit(f"import de tipo desconhecido: {tipo}")
            yield modulo, nome
        return


def main():
    todos = list(imports(Path(sys.argv[1]).read_bytes()))
    sobras = [f"{modulo}.{nome}" for modulo, nome in todos if not modulo.startswith("__wbindgen")]
    print(f"{len(todos)} pedidos, {len(sobras)} sem dono")
    if sobras:
        print("\n".join(sobras[:80]))
        raise SystemExit("::error::o programa pede funcoes que o navegador nao tem")


main()
