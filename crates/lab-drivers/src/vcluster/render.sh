#!/usr/bin/env bash
# Renders the vcluster chart once, in two variants, which the vcluster driver applies in each
# session namespace (D-134, D-178). Needs helm (https://helm.sh/docs/helm/helm_template/) and
# python3 with PyYAML. Run it after changing values.yaml or VERSION, and commit both files.
#   chart.json                  the learner's NetworkPolicies stay inside the virtual cluster;
#                               the chart's policies are the boundary (any cluster, kind included);
#   chart-tenant-policies.json  for a cluster with Calico's kubesec-labs tier (D-178): the
#                               learner's NetworkPolicies are synced to the host
#                               (sync.toHost.networkPolicies.enabled), and the chart's policy for
#                               the learner's pods (vc-work-<release>) is left out, because it allows
#                               all their traffic to each other and no policy of the learner's
#                               could take that away. The tier is the boundary there.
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
helm template vcluster "$work/vcluster" --namespace kubesec-lab-ns-template \
  --values "$here/values.yaml" --set sync.toHost.networkPolicies.enabled=true > "$work/tenant.yaml"
python3 -I -c '
import json, os, sys, yaml
def write(source, target, drop=()):
    docs = [d for d in yaml.safe_load_all(open(source)) if d]
    docs = [d for d in docs if (d["kind"], d["metadata"]["name"]) not in drop]
    json.dump(docs, open(target, "w"), indent=1, sort_keys=True)
    open(target, "a").write("\n")
    print(os.path.basename(target) + ": " + str(len(docs)) + " objects")
write(sys.argv[1], sys.argv[2])
write(sys.argv[3], sys.argv[4], drop={("NetworkPolicy", "vc-work-vcluster")})
' "$work/out.yaml" "$here/chart.json" "$work/tenant.yaml" "$here/chart-tenant-policies.json"
echo "vcluster $VERSION"
