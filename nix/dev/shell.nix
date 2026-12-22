pkgs:
pkgs.mkShell {
  LLVM_COV = "${pkgs.rustc.llvmPackages.llvm}/bin/llvm-cov";
  LLVM_PROFDATA = "${pkgs.rustc.llvmPackages.llvm}/bin/llvm-profdata";
  nativeBuildInputs = with pkgs; [
    actionlint
    cargo
    cargo-audit
    cargo-llvm-cov
    cargo-mutants
    clippy
    cmake
    just
    nixfmt
    pkg-config
    rust-analyzer
    rustc
    rustfmt
  ];
}
