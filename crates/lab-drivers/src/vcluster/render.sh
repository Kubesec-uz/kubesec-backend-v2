#!/usr/bin/env bash
# Renders the vcluster chart once into chart.json, which the vcluster driver applies in each
# session namespace (D-134). Needs helm (https://helm.sh/docs/helm/helm_template/) and python3
# with PyYAML. Run it after changing values.yaml or VERSION, and commit chart.json.
set -euo pipefail
VERSION=0.38.1
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
helm pull vcluster --repo https://charts.loft.sh --version "$VERSION" --destination "$work"
tar -xzf "$work/vcluster-$VERSION.tgz" -C "$work"
# The namespace is a placeholder the driver replaces with the session's namespace.
helm template vcluster "$work/vcluster" --namespace kubesec-lab-ns-template \
  --values "$here/values.yaml" > "$work/out.yaml"
python3 -I -c '
import json, sys, yaml
docs = [d for d in yaml.safe_load_all(open(sys.argv[1])) if d]
json.dump(docs, open(sys.argv[2], "w"), indent=1, sort_keys=True)
open(sys.argv[2], "a").write("\n")
' "$work/out.yaml" "$here/chart.json"
echo "chart.json: $(python3 -I -c 'import json,sys; print(len(json.load(open(sys.argv[1]))))' "$here/chart.json") objects (vcluster $VERSION)"
