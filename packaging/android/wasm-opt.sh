#!/usr/bin/env bash
# Encolhe a versao de navegador no lugar do wasm-opt que o trunk baixa. O wasm-opt percorre cada
# funcao chamando a si mesmo e, com a pilha comum de 8 MB, ja caiu (sinal 11) depois de tres horas
# de compilacao. Aqui a pilha e maior, ha uma segunda tentativa com um trabalho por vez, e o que
# entrou fica guardado se as duas falharem.
#
# WASM_OPT_REAL: o wasm-opt de verdade. WASM_OPT_GUARDAR: a pasta que recebe a entrada na falha.
set -uo pipefail
real=${WASM_OPT_REAL:?diga onde esta o wasm-opt}
ulimit -s 1048576 2>/dev/null || ulimit -s "$(ulimit -H -s)" || true

"$real" "$@"
fim=$?
if [ "$fim" -eq 0 ] || [ "$#" -lt 2 ]; then
  exit "$fim"
fi
{
  echo "::warning::o wasm-opt terminou com $fim (pilha: $(ulimit -s) KB); tentando com um trabalho por vez"
  free -h || true
} >&2
BINARYEN_CORES=1 "$real" "$@"
fim=$?
if [ "$fim" -ne 0 ] && [ -n "${WASM_OPT_GUARDAR:-}" ]; then
  mkdir -p "$WASM_OPT_GUARDAR"
  for arquivo in "$@"; do
    case $arquivo in
      -*) ;;
      *) if [ -f "$arquivo" ]; then cp -- "$arquivo" "$WASM_OPT_GUARDAR/"; fi ;;
    esac
  done
fi
exit "$fim"
