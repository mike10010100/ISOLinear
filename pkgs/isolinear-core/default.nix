{
  lib,
  rustPlatform,
}:

rustPlatform.buildRustPackage {
  pname = "isolinear-core";
  version = "0.10.0";

  src = lib.cleanSource ../..;
  buildAndTestSubdir = "pkgs/isolinear-core";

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
