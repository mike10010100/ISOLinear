{
  description = "ISOLinear — the agent-native, declarative, immutable operating system";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    disko = {
      url = "github:nix-community/disko";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    home-manager = {
      url = "github:nix-community/home-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    impermanence = {
      url = "github:nix-community/impermanence";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.home-manager.follows = "home-manager";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      disko,
      home-manager,
      impermanence,
      ...
    }@inputs:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      nixosConfigurations = {
        workstation = nixpkgs.lib.nixosSystem {
          system = "x86_64-linux";
          specialArgs = { inherit inputs self; };
          modules = [
            disko.nixosModules.disko
            home-manager.nixosModules.home-manager
            impermanence.nixosModules.impermanence
            { nixpkgs.overlays = [ self.overlays.default ]; }
            (
              { config, ... }:
              import ./disko.nix {
                disk = config.isolinear.storage.targetDisk;
                luksMapperName = config.isolinear.storage.luksMapperName;
              }
            )
            ./hosts/workstation
          ];
        };

        vm = nixpkgs.lib.nixosSystem {
          system = "x86_64-linux";
          specialArgs = { inherit inputs self; };
          modules = [
            disko.nixosModules.disko
            home-manager.nixosModules.home-manager
            impermanence.nixosModules.impermanence
            { nixpkgs.overlays = [ self.overlays.default ]; }
            (
              { config, ... }:
              import ./disko.nix {
                disk = config.isolinear.storage.targetDisk;
                luksMapperName = config.isolinear.storage.luksMapperName;
              }
            )
            ./hosts/workstation
            (
              { lib, ... }:
              {
                # QEMU / KVM virtio guest defaults
                isolinear.storage.targetDisk = lib.mkForce "/dev/vda";
                boot.kernelParams = [ "initcall_blacklist=simpledrm_platform_driver_init" ];
                environment.sessionVariables = {
                  AQ_NO_MODIFIERS = "1";
                };
                virtualisation.vmVariant.virtualisation = {
                  graphics = false;
                  memorySize = 4096;
                  cores = 2;
                };
              }
            )
          ];
        };

        vm-image = nixpkgs.lib.nixosSystem {
          system = "x86_64-linux";
          specialArgs = { inherit inputs self; };
          modules = [
            home-manager.nixosModules.home-manager
            { nixpkgs.overlays = [ self.overlays.default ]; }
            ./hosts/vm-image
          ];
        };

        iso = nixpkgs.lib.nixosSystem {
          system = "x86_64-linux";
          specialArgs = { inherit inputs self; };
          modules = [
            { nixpkgs.overlays = [ self.overlays.default ]; }
            ./hosts/iso
          ];
        };

        pi4 = nixpkgs.lib.nixosSystem {
          system = "aarch64-linux";
          specialArgs = { inherit inputs self; };
          modules = [
            home-manager.nixosModules.home-manager
            { nixpkgs.overlays = [ self.overlays.default ]; }
            ./hosts/pi4
          ];
        };

        pi4-sd = self.nixosConfigurations.pi4.extendModules {
          modules = [
            (
              { modulesPath, lib, ... }:
              {
                imports = [ "${modulesPath}/installer/sd-card/sd-image-aarch64.nix" ];
                sdImage = {
                  compressImage = lib.mkDefault true;
                  imageBaseName = lib.mkDefault "isolinear-pi4-sd";
                };
              }
            )
          ];
        };
      };

      # Standalone disko config, consumable via:
      #   nix run github:nix-community/disko -- \
      #     --mode destroy,format,mount --flake .#workstation --argstr disk /dev/nvme1n1
      # Exposed as the UNAPPLIED function so the disko CLI applies its own
      # --argstr overrides; pre-applying with a default would make the
      # override silently ignored (and destroy the default disk!).
      # NOTE: use --argstr (not --arg): disko's `absolute-pathname` option
      # type requires a string, and --arg produces a Nix path literal.
      diskoConfigurations.workstation = import ./disko.nix;

      overlays.default = final: prev: {
        isolinear-core = final.callPackage ./pkgs/isolinear-core { };
        sensor-array = final.callPackage ./pkgs/sensor-array { };
        holodeck = final.callPackage ./pkgs/holodeck { };
        agent-bridge = final.callPackage ./pkgs/agent-bridge { };
      };

      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system}.extend self.overlays.default;
        in
        (nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
          inherit (pkgs)
            isolinear-core
            sensor-array
            holodeck
            agent-bridge
            ;
        })
        // nixpkgs.lib.optionalAttrs (system == "x86_64-linux") {
          iso = self.nixosConfigurations.iso.config.system.build.isoImage;
          vm = self.nixosConfigurations.vm.config.system.build.vm;
          vm-image = self.nixosConfigurations.vm-image.config.system.build.image;
        }
        // nixpkgs.lib.optionalAttrs (system == "aarch64-linux") {
          pi4-sd-image = self.nixosConfigurations.pi4-sd.config.system.build.sdImage;
        }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              nix
              nixfmt
              cargo
              rustc
              clippy
              rustfmt
              pkg-config
              bubblewrap
              git
            ];
            shellHook = ''
              echo "ISOLinear dev shell — system: ${system}"
              echo "Nix: $(nix --version)"
              echo "Rust: $(rustc --version)"
            '';
          };
        }
      );

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt-rfc-style);
    };
}
