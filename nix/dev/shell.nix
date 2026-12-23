{ pkgs, mmz }:
pkgs.mkShell {
  LLVM_COV = "${pkgs.rustc.llvmPackages.llvm}/bin/llvm-cov";
  LLVM_PROFDATA = "${pkgs.rustc.llvmPackages.llvm}/bin/llvm-profdata";
  nativeBuildInputs = (
    with pkgs;
    [
      mmz.packages.${stdenv.hostPlatform.system}.default
      actionlint
      cargo
      cargo-audit
      cargo-llvm-cov
      cargo-mutants
      clippy
      cmake
      just
      moreutils # for chronic
      nixfmt
      pkg-config
      rust-analyzer
      rustc
      rustfmt
    ]
  );
  shellHook = ''
    just install-hooks > /dev/null 2>&1
  '';
}
