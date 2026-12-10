
# Emit the pre-mounted (protected) install configuration carrying the
# free-space partition plan. The orchestrator verifies the install medium,
# validates the plan, and executes partitioning, LUKS, formatting, and mounts
# under the install dashboard, matching full-disk sequencing and timing.
write_free_space_config() {
  if [[ "${1:-}" == "dry" ]]; then
    $needs_mklabel && say "[dry] would initialize GPT on $disk"
    say "[dry] would create an EFI partition and a root partition in the free region"
    say "[dry] partition numbers are assigned by parted at creation, then read back"
    say "[dry] kernel=$kernel_choice"
  fi

  # enable_fallback writes the loader to EFI/BOOT/BOOTX64.EFI as well as
  # EFI/limine. That path is only ever claimed on the Omarchy ESP, which
  # the orchestrator creates, wipefs's and mkfs.fat's in free space; the
  # Windows ESP is never mounted here. Firmware that drops or ignores the
  # "Limine" NVRAM entry (some AMI/MSI boards) still finds the install
  # through the removable-media path, which is the only route left when a
  # boot variable does not survive.
  cat <<-_EOF_ >user_configuration.json
{
    "app_config": null,
    "archinstall-language": "English",
    "auth_config": {},
    "audio_config": { "audio": "pipewire" },
    "bootloader_config": { "bootloader": "Limine", "uki": false, "removable": false },
    "custom_commands": [],
    "omarchy_install": {
        "input_method": "${keyboard_input_method:-none}",
        "input_xkb_layout": "${keyboard_xkb_layout:-}",
        "language": "$language",
        "mode": "protected",
        "target_mount": "/mnt",
        "boot": {
            "esp_mount": "/boot",
            "esp_path": "/EFI/limine",
            "efi_binary": "$limine_efi_binary",
            "enable_fallback": true
        },
        "storage": {
            "esp_device": null,
            "root_device": null,
            "root_mapper": null,
            "luks_uuid": null,
            "kernel": "$kernel_choice"
        },
        "free_space_plan": {
            "disk": "$disk",
            "needs_mklabel": $needs_mklabel,
            "efi_start_b": $EFI_START_B,
            "efi_end_b": $EFI_END_B,
            "root_start_b": $ROOT_START_B,
            "root_end_b": $ROOT_END_B
        }
    },
    "disk_config": {
        "config_type": "pre_mounted_config",
        "mountpoint": "/mnt"
    },
    "hostname": "$hostname",
    "kernels": [ "$kernel_choice" ],
    "network_config": { "type": "iso" },
    "ntp": true,
    "parallel_downloads": 8,
    "script": null,
    "services": [],
    "swap": true,
    "timezone": "$timezone",
    "locale_config": {
        "kb_layout": "$keyboard",
        "sys_enc": "UTF-8",
        "sys_lang": "en_US.UTF-8"
    },
    "mirror_config": {
        "custom_repositories": [],
        "custom_servers": [
$archinstall_custom_servers
        ],
        "mirror_regions": {},
        "optional_repositories": []
    },
    "packages": [
        "base-devel",
        "git",
        "omarchy-keyring",
        "$OMARCHY_SETTINGS_PACKAGE",
        "$OMARCHY_RUNTIME_PACKAGE"
    ],
    "profile_config": {
        "gfx_driver": null,
        "greeter": null,
        "profile": {}
    },
    "version": "3.0.9"
}
_EOF_
}
