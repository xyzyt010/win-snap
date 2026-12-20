# Copyright 2026 simplex-ss contributors
# Distributed under the terms of the GNU General Public License v2

EAPI=8

DESCRIPTION="Minimal screenshot widget with local OCR/VLM text copy"
HOMEPAGE="https://github.com/xyzyt010/win-snap"

if [[ ${PV} == *9999 ]]; then
	inherit git-r3 cargo
	EGIT_REPO_URI="https://github.com/xyzyt010/win-snap.git"
else
	SRC_URI="https://github.com/xyzyt010/win-snap/archive/refs/tags/v${PV}.tar.gz -> ${P}.tar.gz"
	S="${WORKDIR}/win-snap-${PV}"
	inherit cargo
	KEYWORDS="~amd64 ~arm64"
fi

LICENSE="MIT"
SLOT="0"

RDEPEND="
	media-libs/fontconfig
	media-libs/freetype
	app-text/tesseract
	x11-misc/xclip
"
DEPEND="${RDEPEND}"
BDEPEND="virtual/pkgconfig"

src_unpack() {
	if [[ ${PV} == *9999 ]]; then
		git-r3_src_unpack
		cargo_live_src_unpack
	else
		default_src_unpack
	fi
}

src_compile() {
	cargo_src_compile --locked
}

src_install() {
	dobin target/release/win-snap
	domenu win-snap.desktop
	newmenu packaging/win-snap-autostart.desktop win-snap.desktop
	insinto /etc/xdg/autostart
	newins packaging/win-snap-autostart.desktop win-snap.desktop
	doicon -s scalable packaging/win-snap.svg
	dodoc README.md CHANGELOG.md
}
