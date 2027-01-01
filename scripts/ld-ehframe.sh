#!/bin/sh
# SIZE (leg-01): linker wrapper configured in .cargo/config.toml as the
# x86_64-unknown-linux-gnu linker. Passes every argument straight to cc and,
# only when the link produced the release oir executable, runs objcopy to
# drop the .eh_frame/.eh_frame_hdr sections that rustc emits for the (never
# used) unwind tables. rustc links to a temp path under
# target/release/build/oir/<hash>/out/oir and then copies it to
# target/release/oir, so both spellings are matched. Every other invocation
# — --version probes, build-script links, debug/test binaries (panic=unwind
# keeps its .eh_frame), `cargo check` — is a plain pass-through, and an
# objcopy failure leaves the linked binary intact.
out=""
want=""
for a in "$@"; do
  if [ -n "$want" ]; then
    out="$a"
    want=""
    continue
  fi
  case "$a" in
    -o) want=1 ;;
    -o?*) out="${a#-o}" ;;
  esac
done
${CC:-cc} "$@" || exit $?
case "$out" in
  */release/oir | */release/build/oir/*/out/oir)
    if [ -f "$out" ]; then
      objcopy --remove-section=.eh_frame --remove-section=.eh_frame_hdr --strip-section-headers "$out" ||
        echo "ld-ehframe.sh: warning: objcopy failed; keeping .eh_frame in $out" >&2
    fi
    ;;
esac
exit 0
