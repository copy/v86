{
  description = "v86 - x86 PC emulator and x86-to-wasm JIT (isolated build & distro dev environment)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    # NixOS 23.11 is the last release with cached i686-linux (32-bit x86) binaries
    nixpkgs-nixos-i686.url = "github:NixOS/nixpkgs/205fd4226592cc83fd4c0885a3e4c9c400efabb5";
  };

  outputs =
    {
      self,
      nixpkgs,
      nixpkgs-nixos-i686,
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (
        pkgs:
        let
          llvm = pkgs.rustc.llvmPackages;
          pythonEnv = pkgs.python3.withPackages (ps: [ ps.zstandard ]);

          # Route upstream `#!/usr/bin/env node` scripts through Bun so everything
          # runs on Bun without modifying upstream script shebangs.
          bunNodeShim = pkgs.writeShellScriptBin "node" ''
            exec "${pkgs.bun}/bin/bun" "$@"
          '';

          # Pinned to v20210601 per Makefile (google/closure-compiler#3972)
          closureCompiler = pkgs.fetchurl {
            url = "https://repo1.maven.org/maven2/com/google/javascript/closure-compiler/v20210601/closure-compiler-v20210601.jar";
            hash = "sha256-ZPFhxlo9ukLJpPWnnbM1rA51f8ukhs15KCBaxMJY7wg=";
          };

          v86 = pkgs.stdenvNoCC.mkDerivation {
            pname = "v86";
            version = "0.5";

            src = pkgs.lib.cleanSourceWith {
              src = ./.;
              filter =
                path: type:
                let
                  rel = pkgs.lib.removePrefix (toString ./. + "/") (toString path);
                  excluded = [
                    "build"
                    "closure-compiler"
                    "images"
                    "node_modules"
                    "target"
                  ];
                in
                !(builtins.any (dir: rel == dir || pkgs.lib.hasPrefix "${dir}/" rel) excluded)
                && pkgs.lib.cleanSourceFilter path type;
            };

            nativeBuildInputs = [
              pkgs.gnumake
              pkgs.rustc
              pkgs.cargo
              llvm.clang-unwrapped
              llvm.lld
              pkgs.bun
              bunNodeShim
              pkgs.jre_headless
              pkgs.binaryen
              pythonEnv
            ];

            postPatch = ''
              patchShebangs --build gen tools
            '';

            buildPhase = ''
              runHook preBuild
              make -j"$NIX_BUILD_CORES" CLOSURE="${closureCompiler}" all
              runHook postBuild
            '';

            installPhase = ''
              runHook preInstall

              mkdir -p "$out/build"
              cp -r build/v86.wasm build/v86_all.js build/v86_all.js.map build/libv86.js build/libv86.mjs "$out/build/"
              cp -r bios examples "$out/"
              cp index.html v86.css v86.d.ts manifest.json package.json LICENSE Readme.md "$out/"

              runHook postInstall
            '';

            meta = with pkgs.lib; {
              description = "x86 PC emulator and x86-to-wasm JIT, running in the browser";
              homepage = "https://copy.sh/v86/";
              license = licenses.bsd2;
              platforms = platforms.unix;
            };
          };
          nixosPackages = pkgs.lib.optionalAttrs
            (pkgs.stdenv.hostPlatform.isLinux && pkgs.stdenv.hostPlatform.isx86_64)
            (
              let
                nixosSystem = nixpkgs-nixos-i686.lib.nixosSystem {
                  system = "i686-linux";
                  modules = [ ./tools/nixos/configuration.nix ];
                };
                nixosToplevel = nixosSystem.config.system.build.toplevel;
                nixosKernel = nixosSystem.config.system.build.kernel;
                nixosInitrd = nixosSystem.config.system.build.initialRamdisk;
                nixosClosure = pkgs.closureInfo { rootPaths = [ nixosToplevel ]; };

                nixosImage = pkgs.runCommand "v86-nixos-image"
                  {
                    nativeBuildInputs = [
                      pythonEnv
                      pkgs.gnutar
                      pkgs.zstd
                    ];
                  }
                  ''
                    mkdir -p rootfs/{boot,etc,nix/store,proc,sys,dev,run,tmp,var,root,bin,sbin,usr}
                    chmod 1777 rootfs/tmp

                    cp "${nixosKernel}/bzImage" rootfs/boot/bzImage
                    cp "${nixosInitrd}/initrd" rootfs/boot/initrd

                    while IFS= read -r storePath; do
                      cp -a "$storePath" rootfs/nix/store/
                    done < "${nixosClosure}/store-paths"

                    touch rootfs/etc/NIXOS
                    ln -s "${nixosToplevel}/init" rootfs/init
                    ln -s "${nixosToplevel}" rootfs/run/current-system

                    # Pack top-level entries without leading "./" so fs2json.py builds a clean root.
                    # --hard-dereference avoids tarfile hardlink resolution issues; copy-to-sha256 deduplicates by hash.
                    tar --hard-dereference -C rootfs --numeric-owner --owner=0 --group=0 -cf rootfs.tar \
                      boot etc init nix proc sys dev run tmp var root bin sbin usr

                    mkdir -p "$out/nixos"
                    python3 "${./tools/fs2json.py}" --zstd --out "$out/nixos-fs.json" rootfs.tar
                    python3 "${./tools/copy-to-sha256.py}" rootfs.tar "$out/nixos"
                    find "$out/nixos" -name '*.bin' -print0 | xargs -0 -P "$NIX_BUILD_CORES" -n 32 zstd -19 -q --rm
                  '';
              in
              {
                nixos-image = nixosImage;
              }
            );
        in
        {
          default = v86;
          inherit v86;
          closure-compiler = closureCompiler;
        }
        // nixosPackages
      );

      apps = forAllSystems (
        pkgs:
        let
          v86 = self.packages.${pkgs.stdenv.hostPlatform.system}.v86;
          serve = pkgs.writeShellApplication {
            name = "v86-serve";
            runtimeInputs = [ pkgs.bun ];
            text = ''
              DIR="''${1:-${v86}}"
              exec bun "${./tools/serve.js}" "$DIR"
            '';
          };
        in
        {
          default = {
            type = "app";
            program = "${serve}/bin/v86-serve";
            meta.description = "Serve the built v86 web app over HTTP";
          };
          serve = {
            type = "app";
            program = "${serve}/bin/v86-serve";
            meta.description = "Serve the built v86 web app (or a given directory) over HTTP";
          };
        }
      );

      devShells = forAllSystems (
        pkgs:
        let
          llvm = pkgs.rustc.llvmPackages;
          pythonEnv = pkgs.python3.withPackages (ps: [ ps.zstandard ]);
          closureCompiler = self.packages.${pkgs.stdenv.hostPlatform.system}.closure-compiler;
          bunNodeShim = pkgs.writeShellScriptBin "node" ''
            exec "${pkgs.bun}/bin/bun" "$@"
          '';

          commonPackages =
            with pkgs;
            [
              # Core v86 build toolchain (Rust + matching LLVM clang/lld for wasm32 LTO)
              gnumake
              rustc
              cargo
              rustfmt
              clippy
              llvm.clang-unwrapped
              llvm.lld
              bun
              bunNodeShim
              jre_headless
              binaryen
              pythonEnv
              eslint
              jq

              # Distro / image packaging & conversion tools
              zstd
              gzip
              xz
              bzip2
              gnutar
              cpio
              unzip
              p7zip
              curl
              wget
              xorriso
              dosfstools
              mtools
              squashfsTools
            ]
            ++ lib.optionals stdenv.hostPlatform.isLinux [
              e2fsprogs
              parted
              qemu_kvm
            ]
            ++ lib.optionals stdenv.hostPlatform.isDarwin [
              qemu
            ];

          commonShellHook = ''
            export CLOSURE_COMPILER_JAR="${closureCompiler}"

            # Pre-populate the gitignored closure-compiler jar from the Nix store
            # so `make all` works offline and reproducibly without running wget.
            if [ -f Makefile ] && [ -d src/rust ]; then
              if [ ! -e closure-compiler/compiler.jar ] || [ -L closure-compiler/compiler.jar ]; then
                mkdir -p closure-compiler
                ln -sf "${closureCompiler}" closure-compiler/compiler.jar
              fi
            fi
          '';
        in
        {
          default = pkgs.mkShellNoCC {
            name = "v86-dev";
            packages = commonPackages;
            shellHook = commonShellHook;
          };

          test = pkgs.mkShellNoCC {
            name = "v86-test";
            packages =
              commonPackages
              ++ [ pkgs.nasm ]
              ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.gdb ]
              ++ pkgs.lib.optionals (pkgs.stdenv.hostPlatform.isLinux && pkgs.stdenv.hostPlatform.isx86_64) [
                pkgs.gcc_multi
              ];
            shellHook = commonShellHook;
          };
        }
      );
    };
}
