{
  lib,
  rustPlatform,
  pkg-config,
  git,
}:

rustPlatform.buildRustPackage {
  pname = "agent-bridge";
  version = "1.10.0";

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../pkgs
    ];
  };
  buildAndTestSubdir = "pkgs/agent-bridge";

  cargoLock = {
    lockFile = ../../Cargo.lock;
  };

  nativeBuildInputs = [
    pkg-config
  ];

  nativeCheckInputs = [
    git
  ];

  meta = with lib; {
    description = "Ambient HUD Agent Orchestrator & MCP Client for ISOLinear";
    homepage = "https://github.com/mike10010100/ISOLinear";
    license = with licenses; [
      mit
      asl20
    ];
    mainProgram = "isolinear-agent";
    platforms = lib.platforms.linux;
  };
}
