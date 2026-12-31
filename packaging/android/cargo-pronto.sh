#!/usr/bin/env bash
# Faz o papel do cargo para o trunk quando a versao de navegador ja foi compilada em outra
# maquina: responde aos pedidos "cargo build" do solidcraft-web com o que veio pronto, e passa
# qualquer outro pedido ao cargo de verdade.
#
# CARGO_REAL: o cargo de verdade. WEB_PRONTO: a pasta com o mensagens.json da compilacao.
set -euo pipefail
real=${CARGO_REAL:?diga onde esta o cargo}
if [ "${1:-}" = build ]; then
  for pedido in "$@"; do
    if [ "$pedido" = --bin=solidcraft-web ] || [ "$pedido" = solidcraft-web ]; then
      case " $* " in
        *" --message-format=json "*) cat -- "${WEB_PRONTO:?diga onde esta o que veio pronto}/mensagens.json" ;;
      esac
      exit 0
    fi
  done
fi
exec "$real" "$@"
