# Third-party notices shipped in the images

- `typst-assets-fonts-NOTICE`: licenses of the fonts compiled into `core-api` and `worker`
  through `typst-assets` (certificate PDFs). Copied from typst-assets 0.15.1. The SIL Open Font
  License requires this notice to travel with every copy; the Dockerfile puts it in
  `/usr/share/licenses/kubesec/`. Refresh it when typst-assets is upgraded.

Not in the images, but in this repository and mounted into Keycloak:

- `SecLists-LICENSE`: the MIT licence of SecLists, from which `infra/keycloak/common-passwords.txt` is made
  (sources: `infra/keycloak/README.md`).
