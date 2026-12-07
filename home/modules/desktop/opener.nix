# ISOLinear — Smart Intent Opener XDG MIME Handler (Phase 3).
#
# Registers `isolinear-open` as a desktop handler so double-clicking unfamiliar or
# downloaded files (.docx, .stl, .pcap, .sqlite, .epub, .pdf, etc.) lets the Ship's
# Computer inspect, sandbox-preview, launch via binary-cached `nix run`, or promote
# capabilities declaratively.
{
  config,
  lib,
  pkgs,
  ...
}:
{
  xdg.desktopEntries.isolinear-open = {
    name = "ISOLinear Smart Intent Opener";
    comment = "Inspect, sandbox, or open files on demand via the ISOLinear Ship's Computer";
    exec = "isolinear-open %U";
    terminal = false;
    type = "Application";
    noDisplay = true;
    mimeType = [
      "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
      "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
      "application/vnd.openxmlformats-officedocument.presentationml.presentation"
      "application/vnd.oasis.opendocument.text"
      "application/vnd.oasis.opendocument.spreadsheet"
      "application/pdf"
      "application/epub+zip"
      "model/stl"
      "model/obj"
      "application/vnd.tcpdump.pcap"
      "application/vnd.sqlite3"
    ];
  };

  xdg.mimeApps = {
    enable = true;
    defaultApplications = {
      "application/vnd.openxmlformats-officedocument.wordprocessingml.document" = [
        "isolinear-open.desktop"
      ];
      "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" = [
        "isolinear-open.desktop"
      ];
      "application/vnd.openxmlformats-officedocument.presentationml.presentation" = [
        "isolinear-open.desktop"
      ];
      "application/vnd.oasis.opendocument.text" = [ "isolinear-open.desktop" ];
      "application/pdf" = [ "isolinear-open.desktop" ];
      "application/epub+zip" = [ "isolinear-open.desktop" ];
      "model/stl" = [ "isolinear-open.desktop" ];
      "application/vnd.tcpdump.pcap" = [ "isolinear-open.desktop" ];
      "application/vnd.sqlite3" = [ "isolinear-open.desktop" ];
    };
  };
}
