{
  lib,
  rustPlatform,
  pkg-config,
}:

rustPlatform.buildRustPackage {
  pname = "agent-bridge";
  version = "0.1.0";

  src = lib.cleanSource ../..;
  buildAndTestSubdir = "pkgs/agent-bridge";

  cargoLock = {
    lockFile = ../../Cargo.lock;
  };

  nativeBuildInputs = [
    pkg-config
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
