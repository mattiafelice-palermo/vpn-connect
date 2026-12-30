#!/bin/bash
# Builds libopenconnect with OpenSSL and libxml2 linked in. Run inside Linux.
#   build.sh <arm64|x86_64|host>   ("host" is a plain Linux openconnect, for tests against a fake gateway)
set -euo pipefail
# The libraries remember the folder they were built in, so they are built through a neutral name
[ -e /tmp/vpnc ] || ln -s ~/vpn-android-tools /tmp/vpnc
T=/tmp/vpnc; ARCH=$1; API=26
B=$T/out/$ARCH; S=$B/sysroot; mkdir -p "$S"
export ANDROID_NDK_ROOT=$T/android-ndk-r28c
TC=$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64
case $ARCH in
  arm64)  HOST=aarch64-linux-android; SSL=android-arm64;;
  x86_64) HOST=x86_64-linux-android;  SSL=android-x86_64;;
  host)   HOST=; SSL=linux-x86_64;;
esac
SSLARG=(); CONF=()
if [ -n "$HOST" ]; then
  export PATH=$TC/bin:$PATH CC=$HOST$API-clang AR=llvm-ar RANLIB=llvm-ranlib STRIP=llvm-strip NM=llvm-nm
  SSLARG=(-D__ANDROID_API__=$API); CONF=(--host=$HOST)
fi
export CFLAGS="-O2 -fPIC -fstack-protector-strong -D_FORTIFY_SOURCE=2"

PATCH=$(cd "$(dirname "$0")" && pwd)/keep-retrying.patch
( cd $T/src/openconnect-9.21; patch -p1 -N --dry-run < "$PATCH" >/dev/null && patch -p1 < "$PATCH" || patch -p1 -R --dry-run < "$PATCH" >/dev/null )

ssl() {
  mkdir -p $B/openssl; cd $B/openssl
  [ -f $S/lib/libssl.a ] && return
  ( unset CC AR RANLIB; $T/src/openssl-3.5.10/Configure $SSL "${SSLARG[@]}" --prefix=$S --libdir=lib --openssldir=/nonexistent \
    no-shared no-tests no-apps no-docs no-engine no-legacy no-module no-quic no-ui-console
    make -j3 build_libs; make install_dev ) > $B/openssl.log 2>&1
}
xml() {
  mkdir -p $B/libxml2; cd $B/libxml2
  [ -f $S/lib/libxml2.a ] && return
  ( $T/src/libxml2-2.14.6/configure "${CONF[@]}" --prefix=$S --disable-shared --enable-static --with-pic --with-minimum --with-tree --with-output --with-html --with-push
    make -j2 libxml2.la; make install-libLTLIBRARIES; make -C include install ) > $B/libxml2.log 2>&1
}
ssl & p1=$!; xml & p2=$!; wait $p1; wait $p2

# openconnect's configure insists on pkg-config; this answers for the two libraries built above
mkdir -p $B/bin
cat > $B/bin/pkg-config <<P
#!/bin/bash
case " \$* " in
  *" --version "*) echo 0.29.2; exit 0;;
  *" --atleast-pkgconfig-version "*) exit 0;;
esac
lib=
for a in \$*; do case \$a in libxml-2.0*) lib=xml;; openssl|libssl|libcrypto) lib=ssl;; esac; done
[ -n "\$lib" ] || exit 1
case " \$* " in
  *" --modversion "*) [ \$lib = xml ] && echo 2.14.6 || echo 3.5.10;;
  *" --cflags "*) [ \$lib = xml ] && echo "-I$S/include/libxml2" || echo "-I$S/include";;
  *" --libs "*) [ \$lib = xml ] && echo "-L$S/lib -lxml2 -lm" || echo "-L$S/lib -lssl -lcrypto -ldl";;
esac
exit 0
P
chmod +x $B/bin/pkg-config
export PKG_CONFIG=$B/bin/pkg-config
mkdir -p $B/openconnect; cd $B/openconnect
OC=(--without-gnutls --with-openssl --without-openssl-version-check --with-builtin-json --without-libproxy --without-stoken --without-libpskc --without-libpcsclite --without-gssapi --without-lz4 --disable-nls --with-vpnc-script=/bin/true --prefix=$S)
if [ -n "$HOST" ]; then OC+=("${CONF[@]}" --with-java=$TC/sysroot/usr/include --enable-jni-standalone --enable-shared --disable-static); else OC+=(--disable-shared --enable-static); fi
( $T/src/openconnect-9.21/configure "${OC[@]}"; make -j4 $([ -n "$HOST" ] && echo libopenconnect.la || echo openconnect) ) > $B/openconnect.log 2>&1
if [ -n "$HOST" ]; then
  if grep -q "$HOME" .libs/libopenconnect.so; then echo "$HOME is still inside"; exit 1; fi
  llvm-strip --strip-unneeded -o $B/libopenconnect.so .libs/libopenconnect.so; ls -la $B/libopenconnect.so
  llvm-readelf -d $B/libopenconnect.so | grep -E 'NEEDED|SONAME'; llvm-readelf -lW $B/libopenconnect.so | grep LOAD
else ls -la openconnect; ./openconnect --version; fi
