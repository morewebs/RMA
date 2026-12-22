{
  description = "RMA: a console for the coding agents on your computer";

  # Try it:   nix run github:morewebs/RMA
  # NixOS:    add rma.nixosModules.default to your modules, then
  #             programs.rma.enable = true;
  #             programs.rma.desktopShortcut = true;   # optional
  # Overlay:  nixpkgs.overlays = [ inputs.rma.overlays.default ];
  #
  # The package wraps the release's AppImage. nix/release.json names which one.

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      system = "x86_64-linux";
      release = builtins.fromJSON (builtins.readFile ./nix/release.json);

      package =
        pkgs:
        let
          desktop = pkgs.makeDesktopItem {
            name = "rma";
            desktopName = "RMA";
            comment = "A console for the coding agents on your computer";
            exec = "rma";
            icon = "rma";
            categories = [ "Development" ];
          };
        in
        pkgs.appimageTools.wrapType2 {
          pname = "rma";
          inherit (release) version;
          src = pkgs.fetchurl {
            url = "https://github.com/morewebs/RMA/releases/download/v${release.version}/RMA-x86_64.AppImage";
            inherit (release) sha256;
          };
          extraInstallCommands = ''
            install -Dm644 ${desktop}/share/applications/rma.desktop $out/share/applications/rma.desktop
            install -Dm644 ${./src-tauri/icons/128x128.png} $out/share/icons/hicolor/128x128/apps/rma.png
          '';
          meta = {
            description = "A console for the coding agents on your computer";
            homepage = "https://github.com/morewebs/RMA";
            license = pkgs.lib.licenses.asl20;
            mainProgram = "rma";
            platforms = [ system ];
          };
        };
    in
    {
      packages.${system} = {
        rma = package nixpkgs.legacyPackages.${system};
        default = self.packages.${system}.rma;
      };

      overlays.default = final: prev: {
        rma = package final;
      };

      nixosModules.default =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.rma;
        in
        {
          options.programs.rma = {
            enable = lib.mkEnableOption "RMA, a console for coding agents";

            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
              defaultText = lib.literalExpression "rma.packages.\${system}.default";
              description = "The RMA package.";
            };

            desktopShortcut = lib.mkOption {
              type = lib.types.bool;
              default = false;
              description = ''
                Put an RMA launcher on each user's desktop at every graphical login.
                While this is on, a launcher you delete comes back at the next login;
                turning it off leaves the last copy in place.
              '';
            };
          };

          config = lib.mkIf cfg.enable {
            environment.systemPackages = [ cfg.package ];

            # The launcher holds no store path (Exec=rma, Icon=rma), so a copy keeps
            # working across updates. Executable, so Plasma and Xfce trust it.
            systemd.user.services.rma-desktop-shortcut = lib.mkIf cfg.desktopShortcut {
              description = "RMA launcher on the desktop";
              wantedBy = [ "graphical-session.target" ];
              serviceConfig.Type = "oneshot";
              script = ''
                desktop=$(${pkgs.xdg-user-dirs}/bin/xdg-user-dir DESKTOP)
                # xdg-user-dir answers $HOME when no desktop folder is set: leave home alone.
                if [ -n "$desktop" ] && [ "$desktop" != "$HOME" ]; then
                  install -Dm755 ${cfg.package}/share/applications/rma.desktop "$desktop/rma.desktop"
                fi
              '';
            };
          };
        };
    };
}
