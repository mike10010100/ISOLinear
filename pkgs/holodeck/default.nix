{
  lib,
  rustPlatform,
  bubblewrap,
  git,
  nix,
  makeWrapper,
}:

rustPlatform.buildRustPackage {
  pname = "holodeck";
  version = "1.10.0";

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../pkgs
    ];
  };
  buildAndTestSubdir = "pkgs/holodeck";

  cargoLock = {
    lockFile = ../../Cargo.lock;
  };

  nativeBuildInputs = [
    makeWrapper
  ];

  nativeCheckInputs = [
    git
    nix
  ];

  postInstall = ''
    wrapProgram $out/bin/holodeck \
      --prefix PATH : ${
        lib.makeBinPath [
          bubblewrap
          git
          nix
        ]
      }
  '';

  meta = with lib; {
    description = "Agent Execution Engine & MicroVM Simulation Harness for ISOLinear";
    homepage = "https://github.com/mike10010100/ISOLinear";
    license = with licenses; [
      mit
      asl20
    ];
    mainProgram = "holodeck";
    platforms = lib.platforms.linux;
  };
}
