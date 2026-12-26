#!/usr/bin/env bash
# CPU flags of whisper.cpp for one release target, and the check that the
# build used them. Runs in the dist build job.
#
#   Linux arm64 -> ARMv8.2 with half-precision and dot-product instructions
#                  (Raspberry Pi 5, AWS Graviton2 and anything later). With
#                  the ARMv8.0 baseline a transcription takes four times
#                  longer.
#   Windows     -> the optimization flags. The cmake crate drops them with the
#                  Visual Studio generator, and whisper-rs-sys 0.15 does not
#                  put them back.
#   the others  -> nothing to set: GGML_NATIVE=OFF gives AVX2 on x86_64, and
#                  Apple's compiler targets the M1.
#
# Usage: release-cpu-flags.sh <target-triple>          before the build
#        release-cpu-flags.sh --check <target-triple>  after it
set -euo pipefail

usage="usage: release-cpu-flags.sh [--check] <target-triple>"
check=no
if [ "${1:-}" = --check ]; then
  check=yes
  shift
fi
target="${1:?$usage}"

arm_arch=
if [ "$target" = aarch64-unknown-linux-gnu ]; then
  arm_arch="armv8.2-a+dotprod+fp16"
fi

if [ "$check" = no ]; then
  # whisper-rs-sys hands GGML_* and CMAKE_* variables to CMake.
  case "$target" in
    aarch64-unknown-linux-gnu)
      echo "GGML_CPU_ARM_ARCH=$arm_arch"
      ;;
    *-windows-msvc)
      # /MT, because dist links the C runtime statically. A plain cargo build
      # links it dynamically and needs /MD, as the README says.
      echo "CMAKE_C_FLAGS_RELEASE=/nologo /MT /O2 /Ob2 /DNDEBUG"
      echo "CMAKE_CXX_FLAGS_RELEASE=/nologo /MT /O2 /Ob2 /DNDEBUG /EHsc /utf-8"
      ;;
  esac | tee -a "${GITHUB_ENV:-/dev/null}"
  exit 0
fi

# Nothing fails when whisper.cpp is built without optimising, as the Windows
# binaries were up to 0.2.0: they were only 15 times slower.
caches=$(find target -path '*whisper-rs-sys*/out/build/CMakeCache.txt')
if [ -z "$caches" ]; then
  echo "release-cpu-flags: no whisper.cpp build found under target/" >&2
  exit 1
fi
while IFS= read -r cache; do
  echo "$cache"
  for language in C CXX; do
    flags=$(sed -n "s/^CMAKE_${language}_FLAGS_RELEASE:[A-Z]*=//p" "$cache" | tr -d '\r')
    echo "  $language: $flags"
    if ! grep -qE '(^| )[-/]O[23]( |$)' <<< "$flags" || ! grep -qE '(^| )[-/]DNDEBUG( |$)' <<< "$flags"; then
      echo "release-cpu-flags: whisper.cpp was built without optimising" >&2
      exit 1
    fi
  done
  if [ -n "$arm_arch" ] && ! grep -qF "GGML_CPU_ARM_ARCH:STRING=$arm_arch" "$cache"; then
    echo "release-cpu-flags: whisper.cpp was not built for $arm_arch" >&2
    exit 1
  fi
done <<< "$caches"
