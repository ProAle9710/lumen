#!/usr/bin/env bash
# Uso: packaging/fedora/build-rpm.sh VERSION   (p. ej. 0.1.0)
# Construye el RPM a partir del ÁRBOL DE TRABAJO (archivos versionados y nuevos no
# ignorados, sin target/ ni .git), así que incluye cambios sin commitear.
# Resultado: target/rpm/lumen-VERSION-1*.rpm. El build usa red (cargo); ver lumen.spec.
set -euo pipefail
V="${1:?uso: $0 VERSION}"
RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$RAIZ"
TOP="$RAIZ/target/rpmbuild"
rm -rf "$TOP"
mkdir -p "$TOP"/{SOURCES,SPECS,BUILD,RPMS,SRPMS} "$RAIZ/target/rpm"

git ls-files -co --exclude-standard -z \
  | tar --null -T - --transform "s,^,lumen-$V/," -czf "$TOP/SOURCES/lumen-$V.tar.gz"

# RPMBUILD_OPTS="--nodeps" si cargo/rust vienen de rustup y no de RPM.
rpmbuild -bb ${RPMBUILD_OPTS:-} --define "_topdir $TOP" --define "ver $V" "$RAIZ/packaging/fedora/lumen.spec"
cp "$TOP"/RPMS/*/lumen-*.rpm "$RAIZ/target/rpm/"
ls -l "$RAIZ"/target/rpm/*.rpm
