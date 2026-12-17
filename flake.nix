{
  description = "dj-audio: analysing and playing tracks for DJ software";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  };

  outputs = { nixpkgs, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            rustfmt
            clippy
            rust-analyzer
            pkg-config
            # The key (libKeyFinder, with FFTW), audio output (ALSA), decoding stems (ffmpeg).
            libkeyfinder
            alsa-lib
            ffmpeg-headless
          ];
          # Stems are written with ffmpeg 4.4, as Engine writes them: its AAC encoder lays the
          # channels out the same way (`dj_audio_playback::ffmpeg`).
          DJ_AUDIO_FFMPEG4 = "${pkgs.ffmpeg_4-headless}/bin/ffmpeg";
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        };
      });
    };
}
