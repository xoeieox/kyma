#!/bin/bash
# Build the Python harness the goldens run in: the local Archetypal Intelligence
# engine with archetypes-core's 88 catalog swapped in, plus archetypes-core's
# trajectory.py. Needs pyyaml only for compile_pack.py; the harness is stdlib.
# usage: make_harness.sh <archetypes-core dir> <archetypal-intelligence dir> <harness dir>
set -euo pipefail
GC="$1/archetypes_core"; AI="$2/archetypes/core"; H="$3/archetypes"
mkdir -p "$H"/core/{primitives,situations,engine,scenarios,relationships}
touch "$H/__init__.py" "$H/core/__init__.py" "$H/core/engine/__init__.py" "$H/core/scenarios/__init__.py" "$H/core/relationships/__init__.py"
cp "$GC/primitives/catalog.py" "$H/core/primitives/catalog.py"
echo "from archetypes.core.primitives.catalog import PRIMITIVES" > "$H/core/primitives/__init__.py"
cp "$AI/situations/catalog.py" "$H/core/situations/catalog.py"
echo "from archetypes.core.situations.catalog import SITUATIONS" > "$H/core/situations/__init__.py"
cp "$AI"/engine/{tcv,party,pressure,chain}.py "$H/core/engine/"
cp "$AI/scenarios/blocks.py" "$H/core/scenarios/"
sed 's/archetypes_core\.engine/archetypes.core.engine/' "$GC/relationships/trajectory.py" > "$H/core/relationships/trajectory.py"
