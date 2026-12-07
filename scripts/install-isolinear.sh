#!/usr/bin/env bash
# ISOLinear Guided Bare-Metal & Raspberry Pi 4 Installer Wrapper (Phase 5)
#
# Safely orchestrates:
#   1. Target selection (`workstation` with Disko LUKS2+Btrfs+Impermanence, or `pi4` SD/SSD switch)
#   2. Explicit confirmation before any destructive disk formatting
#   3. Durable operator password hash provisioning (/mnt/persist/secrets/iso-password.hash)
#   4. Hardware scan & declarative `nixos-install --flake <flake>#<target>`
#
# Supports `--dry-run` to preview every exact command without touching any disk.

set -euo pipefail

TARGET="workstation"
DISK=""
FLAKE_REF="github:mike10010100/ISOLinear"
GPU_PROFILE="auto"
OPERATOR="iso"
DRY_RUN=0
ASSUME_YES=0

usage() {
  cat <<'EOF'
ISOLinear Guided Bare-Metal Installer

Usage:
  install-isolinear.sh [OPTIONS]

Options:
  --target <workstation|pi4>   Target NixOS configuration (default: workstation)
  --disk </dev/...>            Target block device for workstation Disko partitioning
  --flake <flake-ref>          Flake URL or local checkout path (default: github:mike10010100/ISOLinear)
  --gpu <auto|intel|amd|nvidia> Bare-metal GPU profile hint (default: auto)
  --operator <username>        Operator username (default: iso)
  --dry-run                    Print the exact installation plan without modifying disks
  --yes                        Skip interactive destructive confirmation prompt (use with caution)
  -h, --help                   Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --target)
      TARGET="${2:-}"
      shift 2
      ;;
    --disk)
      DISK="${2:-}"
      shift 2
      ;;
    --flake)
      FLAKE_REF="${2:-}"
      shift 2
      ;;
    --gpu)
      GPU_PROFILE="${2:-}"
      shift 2
      ;;
    --operator)
      OPERATOR="${2:-}"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --yes)
      ASSUME_YES=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: Unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$TARGET" in
  workstation|pi4) ;;
  *)
    echo "Error: --target must be 'workstation' or 'pi4' (got '$TARGET')" >&2
    exit 2
    ;;
esac

case "$GPU_PROFILE" in
  auto|intel|amd|nvidia) ;;
  *)
    echo "Error: --gpu must be one of auto, intel, amd, nvidia (got '$GPU_PROFILE')" >&2
    exit 2
    ;;
esac

if [[ ! "$OPERATOR" =~ ^[a-z_][a-z0-9_-]{0,31}$ ]]; then
  echo "Error: Invalid operator username '$OPERATOR'" >&2
  exit 2
fi

run_or_preview() {
  if [[ "$DRY_RUN" -eq 1 ]]; then
    printf '[DRY-RUN] %s\n' "$*"
  else
    "$@"
  fi
}

echo "================================================================="
echo "  ISOLinear Bare-Metal Installer"
echo "  Target   : $TARGET"
echo "  Flake    : $FLAKE_REF#$TARGET"
echo "  GPU      : $GPU_PROFILE"
echo "  Operator : $OPERATOR"
echo "  Mode     : $([[ "$DRY_RUN" -eq 1 ]] && echo 'DRY-RUN (no disk changes)' || echo 'LIVE INSTALL')"
echo "================================================================="

if [[ "$TARGET" == "pi4" ]]; then
  echo ""
  echo "Raspberry Pi 4 Bridge Console deployment plan (aarch64-linux):"
  echo "  1. Boot official NixOS aarch64 SD image on your Raspberry Pi 4 (4 GB RAM)."
  echo "  2. Connect Ethernet/Wi-Fi and set ANTHROPIC_API_KEY (or GEMINI_API_KEY / OPENAI_API_KEY)."
  echo "  3. Switch directly to the ISOLinear Bridge Console configuration:"
  echo ""
  run_or_preview sudo nixos-rebuild switch --flake "${FLAKE_REF}#pi4"
  echo ""
  echo "Tip: To offload builds from the Pi 4, add your x86_64 workstation to"
  echo "     nix.buildMachines in modules/adaptive/remote-builder.nix."
  exit 0
fi

# Workstation bare-metal install path (Disko LUKS2 + Btrfs + Impermanence)
if [[ -z "$DISK" ]]; then
  if command -v lsblk >/dev/null 2>&1; then
    echo ""
    echo "Available block devices:"
    lsblk -d -o NAME,SIZE,MODEL,TRAN || true
  fi
  if [[ "$DRY_RUN" -eq 1 ]]; then
    DISK="/dev/nvme0n1"
    echo ""
    echo "[DRY-RUN] No --disk supplied; previewing with placeholder $DISK"
  else
    echo ""
    read -r -p "Enter target block device to ERASE and install onto (e.g. /dev/nvme0n1): " DISK
  fi
fi

if [[ ! "$DISK" =~ ^/dev/[a-zA-Z0-9/_-]+$ ]]; then
  echo "Error: Invalid block device path '$DISK' (expected /dev/...)" >&2
  exit 2
fi

if [[ "$DRY_RUN" -eq 0 ]]; then
  if [[ "$EUID" -ne 0 ]]; then
    echo "Error: Live workstation installation requires root privileges (re-run with sudo)." >&2
    exit 1
  fi
  if [[ ! -b "$DISK" ]]; then
    echo "Error: Block device '$DISK' does not exist." >&2
    exit 1
  fi
  if [[ "$ASSUME_YES" -ne 1 ]]; then
    echo ""
    echo "WARNING: ALL DATA ON $DISK WILL BE PERMANENTLY DESTROYED!"
    read -r -p "Type 'DESTROY $DISK' to confirm: " CONFIRM
    if [[ "$CONFIRM" != "DESTROY $DISK" ]]; then
      echo "Aborted by operator." >&2
      exit 1
    fi
  fi
fi

echo ""
echo "[1/4] Partitioning, encrypting (LUKS2), and mounting $DISK via Disko..."
run_or_preview nix --extra-experimental-features "nix-command flakes" \
  run github:nix-community/disko -- \
  --mode destroy,format,mount \
  --flake "${FLAKE_REF}#workstation" \
  --argstr disk "$DISK"

echo ""
echo "[2/4] Provisioning durable operator password hash on /mnt/persist/secrets/${OPERATOR}-password.hash..."
if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "[DRY-RUN] mkdir -p /mnt/persist/secrets && chmod 700 /mnt/persist/secrets"
  echo "[DRY-RUN] openssl passwd -6 <prompted-password> > /mnt/persist/secrets/${OPERATOR}-password.hash && chmod 600 /mnt/persist/secrets/${OPERATOR}-password.hash"
else
  mkdir -p /mnt/persist/secrets
  chmod 700 /mnt/persist/secrets
  if [[ ! -f "/mnt/persist/secrets/${OPERATOR}-password.hash" ]]; then
    read -r -s -p "Set operator password for '${OPERATOR}': " OP_PASS
    echo ""
    read -r -s -p "Confirm operator password: " OP_PASS_CONFIRM
    echo ""
    if [[ -z "$OP_PASS" || "$OP_PASS" != "$OP_PASS_CONFIRM" ]]; then
      echo "Error: Passwords were empty or did not match." >&2
      exit 1
    fi
    printf '%s' "$OP_PASS" | openssl passwd -6 -stdin > "/mnt/persist/secrets/${OPERATOR}-password.hash"
    chmod 600 "/mnt/persist/secrets/${OPERATOR}-password.hash"
  else
    echo "Existing password hash detected at /mnt/persist/secrets/${OPERATOR}-password.hash; preserving."
  fi
fi

echo ""
echo "[3/4] Checking bare-metal hardware profile ($GPU_PROFILE)..."
if [[ "$GPU_PROFILE" != "auto" ]]; then
  echo "  Note: After first boot (or in your local fork checkout), set:"
  echo "    isolinear.hardware.gpu = \"${GPU_PROFILE}\";"
  echo "  in modules/adaptive/hardware-profile.nix."
fi

echo ""
echo "[4/4] Installing ISOLinear NixOS system closure..."
run_or_preview nixos-install --no-root-passwd --flake "${FLAKE_REF}#workstation"

echo ""
echo "ISOLinear installation sequence complete."
