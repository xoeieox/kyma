#!/bin/sh
# Play the scenarios on your own seats: ./run.sh [seats file]
# The seats file (default seats.local.env, see seats.example.env) sets the
# servers and models; anything already set in the shell wins over it.
set -e
here=$(cd "$(dirname "$0")" && pwd)
seats=${1:-${SEATS:-$here/seats.local.env}}
[ -f "$seats" ] || { echo "No seats file at $seats (copy seats.example.env to seats.local.env)"; exit 1; }
while IFS='=' read -r k v; do
  case "$k" in ''|\#*) continue ;; esac
  eval "[ -n \"\${$k+x}\" ]" || export "$k=$(eval echo "$v")"
done < "$seats"
: "${KYMA_SCENARIO_OUT:=$HOME/kyma-runs}"
export KYMA_SCENARIO_OUT
echo "Seats from $seats; runs go to $KYMA_SCENARIO_OUT"
cd "$here/.." && cargo test --no-default-features --lib scenarios::run -- --ignored --nocapture
