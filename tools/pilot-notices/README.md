# Upstream notices for the pilot archives

The locked Cargo publications of `tree-sitter` and `tree-sitter-cpp` omit their top-level MIT licenses. These copies come from the source revisions recorded by the respective `.cargo_vcs_info.json` files. The Tree-sitter publication includes the ICU notice at `src/unicode/LICENSE`, which packaging copies directly from the locked crate.

- [Tree-sitter 0.25.10 MIT license](https://github.com/tree-sitter/tree-sitter/blob/da6fe9beb4f7f67beb75914ca8e0d48ae48d6406/LICENSE)
- [Tree-sitter C++ 0.23.4 MIT license](https://github.com/tree-sitter/tree-sitter-cpp/blob/f41e1a044c8a84ea9fa8577fdd2eab92ec96de02/LICENSE)
- [musl 1.2.5 source release](https://musl.libc.org/releases/musl-1.2.5.tar.gz), which contains the notice for the libc bundled in the Rust x86-64 musl target used by the build.

When updating a crate or the Rust release toolchain, review the bundled native sources and runtime versions for changes to their notices.
