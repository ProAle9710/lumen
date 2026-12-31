# Lumen: fondo animado para GNOME (motor + extensión), instalado a nivel de sistema.
# Uso: packaging/fedora/build-rpm.sh VERSION
# Nota: %build usa cargo con red (descarga crates). No apto para Koji/COPR sin vendor.
%global debug_package %{nil}
%{!?ver:%global ver %{version}}

Name:           lumen
Version:        %{ver}
Release:        1%{?dist}
Summary:        Fondo de escritorio animado para GNOME
License:        MIT
URL:            https://github.com/ProAle9710/lumen
Source0:        lumen-%{version}.tar.gz

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  desktop-file-utils
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconf-pkg-config
Requires:       gnome-shell

%description
Lumen dibuja escenas animadas (estrellas, ondas, ASCII, SVG...) como fondo de
escritorio. Incluye el motor (/usr/bin/lumen), la extensión de GNOME Shell
(lumen@darkware) y las escenas. La extensión se habilita por usuario:
  gnome-extensions enable lumen@darkware

%prep
%autosetup -n lumen-%{version}

%build
cargo build --release --locked -p lumen

%install
install -Dm0755 target/release/lumen %{buildroot}%{_bindir}/lumen

ext=%{buildroot}%{_datadir}/gnome-shell/extensions/lumen@darkware
install -d "$ext"
for f in extension.js prefs.js toml.js escena-toml.js modos.js region.js monitores.js metadata.json; do
    install -m0644 gnome-extension/lumen@darkware/$f "$ext/$f"
done

install -d %{buildroot}%{_datadir}/lumen/escenas
install -m0644 escenas/*.toml %{buildroot}%{_datadir}/lumen/escenas/

icons=%{buildroot}%{_datadir}/icons/hicolor
install -Dm0644 gnome-extension/iconos/lumen.svg $icons/scalable/apps/lumen.svg
install -Dm0644 gnome-extension/iconos/lumen-symbolic.svg $icons/symbolic/apps/lumen-symbolic.svg
for n in 16 32 48 64 128 256 512; do
    install -Dm0644 gnome-extension/iconos/lumen-$n.png $icons/${n}x${n}/apps/lumen.png
done

install -Dm0644 gnome-extension/lumen.desktop %{buildroot}%{_datadir}/applications/lumen.desktop
desktop-file-validate %{buildroot}%{_datadir}/applications/lumen.desktop

%files
%license LICENSE
%{_bindir}/lumen
%{_datadir}/gnome-shell/extensions/lumen@darkware/
%{_datadir}/lumen/
%{_datadir}/icons/hicolor/scalable/apps/lumen.svg
%{_datadir}/icons/hicolor/symbolic/apps/lumen-symbolic.svg
%{_datadir}/icons/hicolor/*/apps/lumen.png
%{_datadir}/applications/lumen.desktop

%changelog
* Wed Dec 30 2026 Lumen <noreply@github.com> - 1.2.2-1
- Barra y vista general con el fondo animado junto a Blur My Shell 81
- Opciones: ajustes propios de cada escena

* Sun Dec 27 2026 Lumen <noreply@github.com> - 1.2.1-1
- Menos uso de CPU, con la misma imagen

* Sun Dec 27 2026 Lumen <noreply@github.com> - 1.2.0-1
- Todas las escenas al doble de resolución

* Mon Dec 14 2026 Lumen <noreply@github.com> - 1.0.0-1
- Primera versión estable: 17 escenas, varios monitores (GNOME y Windows), faro como primera escena

* Mon Dec 14 2026 Lumen <noreply@github.com> - 0.2.3-1
- Faro como primera escena (opción `primera` en la configuración)

* Mon Dec 14 2026 Lumen <noreply@github.com> - 0.2.2-1
- Planeta: la Tierra real (continentes, nubes, hielo polar y luz) en lugar de un planeta inventado
- Escenas nuevas: velero, ciudad y tormenta (17 en total)
- Faro: deslumbramiento gradual cuando el haz apunta al espectador
- Escena laberinto retirada
- Fondo animado en todos los monitores (GNOME y Windows), misma escena sincronizada y pausa por monitor

* Mon Dec 14 2026 Lumen <noreply@github.com> - 0.2.1-1
- Colección de 15 escenas ASCII 3D (nudo, saturno, medusas, newton, faro y aurora nuevas)
- MSI: los builds manuales usan la versión del proyecto y se puede reinstalar la misma versión

* Sun Dec 13 2026 Lumen <noreply@github.com> - 0.2.0-1
- Escenas ASCII 3D y de movimiento nuevas (sólidos, planeta, lava, océano, fuego, acuario) y retirada de los autómatas
- Opción experimental solo_visible (desactivada por defecto)
- Licencia MIT

* Wed Dec 09 2026 Lumen <noreply@example.com> - %{version}-1
- Paquete inicial
