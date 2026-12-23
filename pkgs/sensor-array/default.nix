{
  lib,
  rustPlatform,
  pkg-config,
}:

rustPlatform.buildRustPackage {
  pname = "sensor-array";
  version = "1.10.0";

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../pkgs
      ../../chips
    ];
  };
  buildAndTestSubdir = "pkgs/sensor-array";

  cargoLock = {
    lockFile = ../../Cargo.lock;
  };

  nativeBuildInputs = [
    pkg-config
  ];

  meta = with lib; {
    description = "Agent-native MCP Telemetry & Control Daemon for ISOLinear";
    homepage = "https://github.com/mike10010100/ISOLinear";
    license = with licenses; [
      mit
      asl20
    ];
    mainProgram = "sensor-array";
    platforms = lib.platforms.linux;
  };
}
