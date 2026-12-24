# ClusterFuzzLite builds the fuzz targets in this image (see
# .github/workflows/fuzz.yml). OSS-Fuzz's Rust builder has nightly Rust and
# cargo-fuzz built in. Pinned by digest; Dependabot keeps it up to date.
FROM gcr.io/oss-fuzz-base/base-builder-rust:v1@sha256:a31c846ff55a025774ff295f6d9167d3741dccd8dece639ec77f66450c082499
COPY . $SRC/revu
WORKDIR $SRC/revu
COPY .clusterfuzzlite/build.sh $SRC/
