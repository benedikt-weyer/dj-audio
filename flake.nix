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

          # For the inspector (`inspector/`): the libraries its window loads at run time, ONNX
          # Runtime for energy and vocals, and the weights of Beat This! (MIT). Essentia's models
          # (CC BY-NC-SA) are not fetched: it looks for them in Open Engine Lib's data folder.
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (with pkgs; [
            wayland
            libxkbcommon
            vulkan-loader
            libGL
            libx11
            libxcursor
            libxi
            libxrandr
            alsa-lib
          ]);
          DJ_AUDIO_ONNXRUNTIME = "${pkgs.onnxruntime}/lib/libonnxruntime.so";
          DJ_AUDIO_MODELS = "${pkgs.linkFarm "beat-this-models" [
            {
              name = "mel_spectrogram.onnx";
              path = pkgs.fetchurl {
                url = "https://raw.githubusercontent.com/danigb/beat-this-rs/1ae768e78f1ad83b0ed3886241dc29ffde853c40/models/mel_spectrogram.onnx";
                sha256 = "fdd59e65c515331308e4c8841edf99972deca646bdf6197744c2a5b7755e3de9";
              };
            }
            {
              name = "beat_this.onnx";
              path = pkgs.fetchurl {
                url = "https://github.com/danigb/beat-this-rs/releases/download/model-large/beat_this.onnx";
                sha256 = "5f810debe53459b559127fb55bbad40035bb47cc567b20e501670f968c770f02";
              };
            }
          ]}";
        };
      });
    };
}
