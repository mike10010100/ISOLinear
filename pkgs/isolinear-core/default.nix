{
  lib,
  rustPlatform,
  git,
}:

rustPlatform.buildRustPackage {
  pname = "isolinear-core";
  version = "1.10.0";

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../pkgs
    ];
  };
  buildAndTestSubdir = "pkgs/isolinear-core";

  nativeCheckInputs = [ git ];

  cargoLock = {
    lockFile = ../../Cargo.lock;
  };

  meta = with lib; {
    description = "Shared domain primitives, error models, and path security for ISOLinear";
    homepage = "https://github.com/mike10010100/ISOLinear";
    license = with licenses; [
      mit
      asl20
    ];
    platforms = lib.platforms.linux;
  };
}
