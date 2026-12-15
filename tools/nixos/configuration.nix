{ pkgs, modulesPath, ... }:
{
  imports = [
    (modulesPath + "/profiles/minimal.nix")
  ];

  # v86 loads bzImage + initrd directly from /boot via 9pfs
  boot.loader.grub.enable = false;

  # Keep initrd lean so v86 downloads and boots quickly
  boot.initrd.includeDefaultModules = false;
  boot.initrd.kernelModules = [
    "virtio"
    "virtio_ring"
    "virtio_pci"
    "9p"
    "9pnet"
    "9pnet_virtio"
    "i8042"
    "atkbd"
  ];
  boot.initrd.availableKernelModules = [
    "serio_raw"
  ];
  # Explicitly load PS/2 input drivers (i8042 is a module and won't auto-probe without ACPI)
  boot.kernelModules = [
    "i8042"
    "atkbd"
    "psmouse"
    "evdev"
    "virtio_net"
    "ne2k-pci"
  ];

  # Root filesystem served lazily by v86 over virtio-9p
  fileSystems."/" = {
    device = "host9p";
    fsType = "9p";
    neededForBoot = true;
    options = [
      "trans=virtio"
      "version=9p2000.L"
      "cache=loose"
    ];
  };

  fileSystems."/tmp" = {
    device = "tmpfs";
    fsType = "tmpfs";
    options = [ "mode=1777" ];
  };

  networking.hostName = "nixos";
  networking.useDHCP = true;
  networking.firewall.enable = false;

  # Auto-login as root on VGA console (tty1) and serial console (ttyS0)
  services.getty.autologinUser = "root";
  services.getty.helpLine = ''
    Welcome to NixOS 23.11 (i686) running in v86!
  '';

  # Keep the Nix CLI available while minimizing closure & boot overhead
  nix.enable = true;
  nix.settings.sandbox = false;
  nix.settings.experimental-features = [ "nix-command" "flakes" ];

  documentation.enable = false;
  documentation.nixos.enable = false;
  documentation.man.enable = false;
  documentation.info.enable = false;

  # Disable services that add boot latency or aren't useful in v86
  services.timesyncd.enable = false;
  services.udisks2.enable = false;
  security.polkit.enable = false;
  security.audit.enable = false;
  boot.enableContainers = false;
  hardware.enableRedistributableFirmware = false;
  systemd.services.systemd-udev-settle.enable = false;
  systemd.services.systemd-random-seed.enable = false;

  environment.systemPackages = with pkgs; [
    vim
    curl
    htop
    file
    neofetch
  ];

  system.stateVersion = "23.11";
}
