}

# kmscon reads keys through XKB, not the console keymap, and the password
# typed in it is typed again at boot under that keymap: the layouts must place
# keys alike. From systemd's table, the one localectl and the installed system
# use.
omarchy_keymap_xkb() {
  local keymap=${1:-us} layout="" model=- variant=- options=-
  if ! read -r layout variant options < <(omarchy_keymap_xkb_extra "$keymap"); then
    read -r layout model variant options < <(awk -v k="$keymap" '$1 == k { print $2, $3, $4, $5; exit }' /usr/share/systemd/kbd-model-map 2>/dev/null) || true
  fi
  printf '%s %s %s %s\n' "${layout:-us}" "${model:--}" "${variant:--}" "${options:--}"
}

# Han characters take a different form in each CJK language, and Noto's
# collection carries every one of them: draw them as the language writes them.
omarchy_kmscon_face() {
  case $1 in
    ja) printf 'Noto Sans Mono CJK JP' ;;
    ko) printf 'Noto Sans Mono CJK KR' ;;
    zh-TW) printf 'Noto Sans Mono CJK TC' ;;
    *) printf 'Noto Sans Mono CJK SC' ;;
  esac
}

# Pixel height for about 180 columns (cells are 0.6 of the height wide), as
# many as the console's own font gives a laptop panel: the 81-column logo then
# spans under half the screen, as it did there. At least 44 rows (a row is 1.33
# of the height), so an ultrawide panel is sized by its height, and never under
# 14 px, which a small screen stays readable at.
omarchy_kmscon_font_size() {
  local w h size
  { IFS=, read -r w h </sys/class/graphics/fb0/virtual_size; } 2>/dev/null || { w=1280 h=800; }
  size=$((w / 108))
  ((h / 58 < size)) && size=$((h / 58))
  ((size < 14)) && size=14
  printf '%s' "$size"
}

omarchy_kmscon() {
  local log=$1 keymap=$2 language=$3 color=${4#\#}
