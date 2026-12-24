#!/bin/bash
# Construit DPDK, Intel Media Transport Library (MTL) et le codec JPEG XS (SVT-JPEG-XS, avec son
# greffon pour MTL) pour le Core, installés sous
# /opt/strata/lib/mtl (le chemin final : DPDK y cherche ses pilotes). Utilisé par la release.
# Aussi MTL Manager (le démon root de MTL qui charge le programme XDP et passe les sockets AF_XDP
# au Core : le mode AF_XDP du ST 2110), avec son programme XDP.
#
#   scripts/build-mtl.sh <dossier de travail> [<dossier de sortie>]
#
# La sortie reçoit lib/mtl/lib/ (libmtl.so, les bibliothèques et les pilotes DPDK), prête à
# archiver : la même disposition que sous /opt/strata/lib/mtl ; et mtl-manager/ (MtlManager,
# mtl.xdp.o), que l'installateur copie à root sous /usr/lib/strata/mtl-manager (jamais dans
# /opt/strata, au compte du service : root n'y lance rien).
set -euo pipefail
WORK=$(realpath "$1")
OUT=$(realpath "${2:-$WORK/out}")
PREFIX=/opt/strata/lib/mtl
DPDK_VERSION=v26.07
MTL_REV=1c5bb95a19000405c0eaccb36c209240d1af8a6d
mkdir -p "$WORK" "$OUT"
cd "$WORK"
if [ ! -d mtl ]; then
  git clone -q https://github.com/OpenVisualCloud/Media-Transport-Library.git mtl
fi
git -C mtl checkout -q -f "$MTL_REV"
# Mode Noyau : la mémoire de réception de chaque flux passe de 4 à 32 Mo. 4 Mo ne tiennent que
# quelques dizaines de ms de HD : au moindre à-coup, Linux jetait des paquets (UdpRcvbufErrors).
RX=mtl/lib/src/datapath/mt_dp_socket.c
sed -i -e 's/^#define MT_RX_DP_SOCKET_RCVBUF_MAX (4 \* 1024 \* 1024)$/#define MT_RX_DP_SOCKET_RCVBUF_MAX (32 * 1024 * 1024)/' \
  -e 's/RTE_MIN(mt_if_nb_rx_desc(impl, port) \* entry->pool_element_sz,$/RTE_MIN(8 * mt_if_nb_rx_desc(impl, port) * entry->pool_element_sz,/' "$RX"
[ "$(grep -cE 'RCVBUF_MAX \(32 \* 1024|RTE_MIN\(8 \* mt_if_nb_rx_desc' "$RX")" = 2 ] || { echo "MTL : la mémoire de réception n'est plus à cet endroit" >&2; exit 1; }
# Mode Noyau : la mémoire d'envoi de chaque flux. MTL gardait celle de Linux (208 Ko, une demi-
# milliseconde de HD) : une carte qui rendait ses paquets un peu tard, et Linux refusait les
# suivants ; un trou au milieu de l'image. 8 Mo (doublés par Linux) : ils attendent leur tour.
sed -i '/^  \/\* bind to device \*\/$/{N;/mt_kernel_if_name(entry->parent, port)/i\
  /* a late tx completion must not refuse the packets of the current frame */\
  int sndbuf_sz = 8 * 1024 * 1024;\
  if (setsockopt(fd, SOL_SOCKET, SO_SNDBUFFORCE, \&sndbuf_sz, sizeof(sndbuf_sz)) < 0 \&\&\
      setsockopt(fd, SOL_SOCKET, SO_SNDBUF, \&sndbuf_sz, sizeof(sndbuf_sz)) < 0)\
    warn("%s(%d,%d), set sndbuf %d fail\\n", __func__, port, idx, sndbuf_sz);\

}' "$RX"
[ "$(grep -c 'SO_SNDBUFFORCE, &sndbuf_sz' "$RX")" = 1 ] || { echo "MTL : la mémoire d'envoi n'est plus à cet endroit" >&2; exit 1; }
# Mode Noyau : le fil de MTL dort 1 ms quand il n'a rien à faire, réveillé par une alarme posée avant
# qu'il n'attende. Sonnée entre les deux, elle était perdue et il dormait 1 s : une seconde d'image
# perdue, de temps en temps. Il attend maintenant la durée voulue, sans alarme.
SCH=mtl/lib/src/mt_sch.c
sed -i -e '/^static void sch_sleep_alarm_handler(void\* param) {$/,/^}$/d' \
  -e '/^static void sch_sleep_wakeup(struct mtl_sch_impl\* sch) {$/,/^}$/d' \
  -e '/^    rte_eal_alarm_set(sleep_us, sch_sleep_alarm_handler, sch);$/d' \
  -e 's/&sch->sleep_wake_mutex, NS_PER_S);$/\&sch->sleep_wake_mutex, sleep_us * NS_PER_US);/' "$SCH"
{ grep -q 'sleep_wake_mutex, sleep_us \* NS_PER_US);' "$SCH" && ! grep -q 'sch_sleep_alarm_handler\|sch_sleep_wakeup' "$SCH"; } || { echo "MTL : le sommeil de ses fils n'est plus à cet endroit" >&2; exit 1; }
if [ ! -d dpdk ]; then
  git clone -q --depth 1 --branch "$DPDK_VERSION" https://github.com/DPDK/dpdk.git dpdk
  for p in mtl/patches/dpdk/${DPDK_VERSION#v}/*.patch; do git -C dpdk apply "$(realpath "$p")"; done
fi
# Les bibliothèques se trouvent entre elles ($ORIGIN, et les pilotes deux crans plus haut) ;
# DPDK cherche ses pilotes au chemin final (/opt/strata/lib/mtl/lib/dpdk/pmds-*).
export LDFLAGS='-Wl,-rpath,$ORIGIN:$ORIGIN/../..'
cd "$WORK/dpdk"
rm -rf build
meson setup build --prefix="$PREFIX" --libdir=lib -Dplatform=generic -Dtests=false -Ddisable_apps='*' \
  -Denable_drivers='bus/pci,bus/vdev,bus/auxiliary,common/iavf,mempool/ring,mempool/stack,mempool/bucket,net/ice,net/iavf,net/i40e,net/af_xdp,net/af_packet,dma/idxd,dma/ioat'
ninja -C build
DESTDIR="$WORK/stage" ninja -C build install
export PKG_CONFIG_PATH="$WORK/stage$PREFIX/lib/pkgconfig"
# Le pkg-config de DPDK donne le préfixe final : on construit MTL contre la copie posée.
sed -i "s|^prefix=.*|prefix=$WORK/stage$PREFIX|" "$PKG_CONFIG_PATH"/libdpdk*.pc
cd "$WORK/mtl"
rm -rf build-strata
meson setup build-strata --prefix="$PREFIX" --libdir=lib
ninja -C build-strata
DESTDIR="$WORK/stage" ninja -C build-strata install
# JPEG XS (ST 2110-22) : SVT-JPEG-XS et son greffon pour MTL, posés à côté de libmtl (le Core
# l'inscrit auprès de MTL au démarrage). La version est celle que MTL donne.
JXS_REV=$(sed -n 's/^SVT_JPEG_XS_VER=//p' "$WORK/mtl/versions.env")
cd "$WORK"
if [ ! -d svt-jpeg-xs ]; then
  git clone -q https://github.com/OpenVisualCloud/SVT-JPEG-XS.git svt-jpeg-xs
fi
git -C svt-jpeg-xs fetch -q origin "$JXS_REV" 2>/dev/null || true
git -C svt-jpeg-xs checkout -q "$JXS_REV"
rm -rf svt-jpeg-xs/Build/strata svt-jpeg-xs/mtl-plugin/build-strata
cmake -S svt-jpeg-xs -B svt-jpeg-xs/Build/strata -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$PREFIX" \
  -DCMAKE_INSTALL_LIBDIR=lib -DBUILD_SHARED_LIBS=ON -DBUILD_APPS=OFF -DBUILD_TESTING=OFF
cmake --build svt-jpeg-xs/Build/strata -j"$(nproc)"
DESTDIR="$WORK/stage" cmake --install svt-jpeg-xs/Build/strata
for pc in "$WORK/stage$PREFIX"/lib/pkgconfig/mtl.pc "$WORK/stage$PREFIX"/lib/pkgconfig/SvtJpegxs.pc; do
  [ -f "$pc" ] && sed -i "s|^prefix=.*|prefix=$WORK/stage$PREFIX|" "$pc"
done
export PKG_CONFIG_PATH="$WORK/stage$PREFIX/lib/pkgconfig:$PKG_CONFIG_PATH"
meson setup svt-jpeg-xs/mtl-plugin/build-strata svt-jpeg-xs/mtl-plugin --prefix="$PREFIX" --libdir=lib
ninja -C svt-jpeg-xs/mtl-plugin/build-strata
DESTDIR="$WORK/stage" meson install -C svt-jpeg-xs/mtl-plugin/build-strata
test -f "$WORK/stage$PREFIX/lib/libst_plugin_st22_svt_jpeg_xs.so"

# MTL Manager : sans le chemin des bibliothèques de MTL (il ne lie que libxdp et libbpf du
# système). Le programme XDP (clang, cible bpf) demande les en-têtes 32 bits (gcc-multilib).
# Sans libxdp ni libbpf, meson le construirait sans AF_XDP : refusé.
cd "$WORK/mtl/manager"
rm -rf build-strata
env -u LDFLAGS meson setup build-strata --prefix=/usr/lib/strata/mtl-manager
env -u LDFLAGS ninja -C build-strata
if ! readelf -d build-strata/MtlManager | grep -q 'libxdp\.so' || [ ! -f build-strata/mtl.xdp.o ]; then
  echo "MTL Manager built without AF_XDP (libxdp-dev, libbpf-dev, clang, llvm, gcc-multilib needed)" >&2
  exit 1
fi

# La sortie : les bibliothèques (sans en-têtes ni pkg-config), les pilotes DPDK, les licences.
rm -rf "$OUT/lib/mtl"
mkdir -p "$OUT/lib/mtl/lib"
cp -a "$WORK/stage$PREFIX/lib/." "$OUT/lib/mtl/lib/"
rm -rf "$OUT/lib/mtl/lib/pkgconfig"
find "$OUT/lib/mtl" -name '*.a' -delete
cp "$WORK/mtl/LICENSE" "$OUT/lib/mtl/LICENSE-MTL.txt"
cp "$WORK/svt-jpeg-xs/LICENSE.md" "$OUT/lib/mtl/LICENSE-SVT-JPEG-XS.md"
cp "$WORK/dpdk/license/bsd-3-clause.txt" "$OUT/lib/mtl/LICENSE-DPDK.txt" 2>/dev/null || true
rm -rf "$OUT/mtl-manager"
mkdir -p "$OUT/mtl-manager"
install -m 0755 "$WORK/mtl/manager/build-strata/MtlManager" "$OUT/mtl-manager/MtlManager"
install -m 0644 "$WORK/mtl/manager/build-strata/mtl.xdp.o" "$OUT/mtl-manager/mtl.xdp.o"
cp "$WORK/mtl/LICENSE" "$OUT/mtl-manager/LICENSE-MTL.txt"
echo "MTL ready in $OUT/lib/mtl, MTL Manager in $OUT/mtl-manager"
