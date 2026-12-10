# The setup form: every question Omarchy asks a human to describe their machine
# — language, keyboard, account, hostname, timezone — the table they are reviewed
# in, plus the rules those answers are checked against. Shared by the two places that ask them: the ISO
# configurator's user step and this package's first-boot owner setup
# (omarchy-provision-owner). Sourced by both, so the copies cannot drift the way
# the keyboard list already did.
#
# Every prompt reports one of three statuses, and both callers read them the
# same way:
#
#   0    field is set, move on
#   1    Esc — unwind to the start of the form
#   130  Ctrl+C — a per-caller side channel (the installer arms deferred
#        provisioning or toggles encryption; first-boot setup offers a reboot)
#
# gum is the reason those two are the whole vocabulary: Esc and Ctrl+C are the
# only keys any gum widget exits on, and Ctrl+C arrives as a byte in raw mode,
# so it never reaches the shell as SIGINT. Act on the status, never on a trap.
#
# Callers supply `notice <message> <seconds>` for validation feedback, and set
# the variables these prompts write: language, keyboard, keyboard_label,
# keyboard_input_method, keyboard_xkb_layout, username,
# password, password_confirmation, full_name, email_address, hostname, timezone.
#
# Callers may also set OMARCHY_FORM_LANGUAGE (a language registry code for the
# form's text), OMARCHY_FORM_KEYBOARD_DEFAULT (a layout label to preselect),
# OMARCHY_FORM_TIMEZONE_DEFAULT (a timezone that beats the network's guess) and
# OMARCHY_FORM_TIMEZONE_FALLBACK (one used only when that guess fails).
# omarchy_prompt_language sets the first and, from the language picked, the
# second and fourth.

# The form is drawn on the Linux console, whose font (console-font.sh) covers
# Latin, Cyrillic and Greek. These are the languages it can be read in there;
# any other is listed under its English name and leaves the form in English.
OMARCHY_FORM_CONSOLE_LANGUAGES='bg ca cs da de el en es-MX et fi fil fr ga hr hu id is it lt lv ms nl no pl pt pt-BR ro ru sk sl sr sv sw tr uk uz'

OMARCHY_FORM_BACK=1
OMARCHY_FORM_SIGNAL=130

# How every screen of the form looks. gum's key hints ("enter submit") are
# hardcoded English and add nothing to prompts that already say what to do.
export GUM_CHOOSE_SHOW_HELP=false GUM_CONFIRM_SHOW_HELP=false GUM_FILTER_SHOW_HELP=false GUM_INPUT_SHOW_HELP=false
export GUM_CONFIRM_PROMPT_FOREGROUND="6"
export GUM_CONFIRM_SELECTED_FOREGROUND="0"
export GUM_CONFIRM_SELECTED_BACKGROUND="2"
export GUM_CONFIRM_UNSELECTED_FOREGROUND="7"
export GUM_CONFIRM_UNSELECTED_BACKGROUND="0"
# gum asks COLORTERM how many colours the console has. The installer's login
# shell says truecolor, so gum sends its colours as they are and the kernel
# settles each on the nearest of the console's sixteen: the palette's purple
# for prompts and selections. First-boot setup is a systemd unit with no
# COLORTERM, where gum picks from sixteen itself and lands on blue and red.
export COLORTERM=${COLORTERM:-yes}

# The English layouts lead, then everything else alphabetically. gum choose
# paginates in --height-sized pages and jumps to the page holding --selected,
# so an alphabetical English (US) landed deep enough to sit alone at the edge
# of a page of layouts nobody scanning for it reads. Up here the default and
# its variants are the first thing on screen no matter how the list grows.
OMARCHY_KEYBOARD_LAYOUTS=$'English (US)|us
English (UK)|uk
English (US, Dvorak)|dvorak
English (US, Colemak)|colemak
Belarusian|by
Belgian|be-latin1
Bulgarian|bg-cp1251
Chinese (Simplified, Pinyin)|us|pinyin
Croatian|croat
Czech|cz
Danish|dk-latin1
Dutch|nl
Estonian|et
Finnish|fi
French|fr-latin1
French (Canada)|cf
French (Switzerland)|fr_CH-latin1
Georgian|ge
German|de-latin1
German (Switzerland)|de_CH-latin1
Greek|gr
Hebrew|il
Hong Kong (Cangjie)|us|cangjie5
Hungarian|hu
Icelandic|is-latin1
Irish|ie
Italian|it
Japanese|jp106|mozc
Japanese (US keyboard)|us|mozc
Kazakh|kazakh
Korean|us|hangul|kr:kr104
Kyrgyz|kyrgyz
Lao|us||la
Latvian|lv
Lithuanian|lt
Macedonian|mk-utf
Norwegian|no-latin1
Polish|pl
Portuguese|pt-latin1
Portuguese (Brazil)|br-abnt2
omarchy_form_text() {
  local language=${OMARCHY_FORM_LANGUAGE:-en} text key=$1 arg i=1
  local -a catalogs=("$omarchy_form_i18n/en/cli.json")
  [[ $language =~ ^[a-z]{2,3}(-[A-Z]{2})?$ && -r $omarchy_form_i18n/$language/cli.json ]] &&
    catalogs=("$omarchy_form_i18n/$language/cli.json" "${catalogs[@]}")
  text=$(jq -rn --arg key "$1" 'first(inputs | .[$key] // empty) // empty' "${catalogs[@]}" 2>/dev/null) || text=""
  text=${text:-$key}
  shift
  for arg in "$@"; do
    text=${text//"%$i"/"$arg"}
    i=$((i + 1))
  done
  printf '%s' "$text"
}

# Beside this file in the runtime, and beside the copy the ISO vendors.
omarchy_form_language_defaults=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/language-defaults.json

omarchy_form_language_drawn() {
  [[ " $OMARCHY_FORM_CONSOLE_LANGUAGES " == *" $1 "* ]]
}

omarchy_form_language_label() {
  local field=englishName
  omarchy_form_language_drawn "$1" && field=name
  jq -r --arg code "$1" --arg field "$field" '.[$code][$field] // $code' "$omarchy_form_i18n/locales.json" 2>/dev/null || printf '%s' "$1"
}

# What follows from the language: the form's own text, the layout preselected
# in the keyboard step and, for when the network cannot guess one, its
# country's timezone. A layout the install media preset wins. A language with
# no single country (English, Arabic, Swahili, Tamil) falls back to UTC: with
# no fallback the timezone step opens on a search, where Enter takes the first
# zone, Africa/Abidjan.
omarchy_form_use_language() {
  local defaults=$omarchy_form_language_defaults keyboard_default="" timezone_default=""
  language=$1
  OMARCHY_FORM_LANGUAGE=en
  omarchy_form_language_drawn "$language" && OMARCHY_FORM_LANGUAGE=$language

  if [[ -r $defaults ]]; then
    keyboard_default=$(jq -r --arg code "$language" '.[$code].keyboard // empty' "$defaults" 2>/dev/null) || keyboard_default=""
    timezone_default=$(jq -r --arg code "$language" '.[$code].timezone // empty' "$defaults" 2>/dev/null) || timezone_default=""
  fi
  OMARCHY_FORM_KEYBOARD_DEFAULT=${omarchy_form_keyboard_preset:-${keyboard_default:-English (US)}}
  OMARCHY_FORM_TIMEZONE_FALLBACK=${timezone_default:-UTC}
}

# Every Omarchy language, English first and the rest alphabetical by what is
# shown, with the current one selected.
omarchy_prompt_language() {
  local choice status drawn
  drawn=$(printf '%s\n' $OMARCHY_FORM_CONSOLE_LANGUAGES | jq -R . | jq -sc .)
  choice=$(jq -r --argjson drawn "$drawn" '
      to_entries
      | map({code: .key, label: (if (.key | IN($drawn[])) then .value.name else .value.englishName end)})
      | sort_by(.code != "en", (.label | sub("^Í"; "I") | sub("^Č"; "C") | ascii_downcase))
      | .[] | "\(.label)\t\(.code)"
    ' "$omarchy_form_i18n/locales.json" |
    gum choose --height 10 --label-delimiter $'\t' --selected "$(omarchy_form_language_label "${language:-en}")" \
      --header "$(omarchy_form_text setupForm.languageHeader)") && status=0 || status=$?
  ((status == 0)) || return $status
  [[ -n $choice ]] || return 1

  omarchy_form_use_language "$choice"
}

omarchy_persist_input_selection() {
  local target_root=${1:-} method=${keyboard_input_method:-none} layout=${keyboard_xkb_layout:-}
  case "$method" in none | mozc | hangul | pinyin | chewing | cangjie5) ;; *) return 1 ;; esac
  case "$layout" in "" | kr | kr:kr104 | la) ;; *) return 1 ;; esac
  mkdir -p "$target_root/etc/omarchy"
  printf 'INPUT_METHOD=%s\nXKB_LAYOUT=%s\n' "$method" "$layout" > "$target_root/etc/omarchy/input-method"
}

omarchy_prompt_username() {
  local status
  while true; do
    username=$(gum input --placeholder "$(omarchy_form_text setupForm.usernamePlaceholder)" --prompt.foreground="#845DF9" --prompt "$(omarchy_form_text setupForm.usernamePrompt)") && status=0 || status=$?
    ((status == 0)) || return $status

    if [[ "$username" =~ $OMARCHY_USERNAME_PATTERN ]]; then
      if [[ "$username" =~ $OMARCHY_RESERVED_USERNAMES ]]; then
        notice "$(omarchy_form_text setupForm.usernameReserved)" 1
      elif omarchy_username_taken "$username"; then
        notice "$(omarchy_form_text setupForm.usernameTaken)" 1
      else
        return 0
      fi
    else
      notice "$(omarchy_form_text setupForm.usernameInvalid)" 1
    fi
  done
}

omarchy_prompt_password() {
  local status
  while true; do
    password=$(gum input --placeholder "$(omarchy_form_text setupForm.passwordPlaceholder)" --prompt.foreground="#845DF9" --password --prompt "$(omarchy_form_text setupForm.passwordPrompt)") && status=0 || status=$?
    ((status == 0)) || return $status
    password_confirmation=$(gum input --placeholder "$(omarchy_form_text setupForm.confirmPlaceholder)" --prompt.foreground="#845DF9" --password --prompt "$(omarchy_form_text setupForm.confirmPrompt)") && status=0 || status=$?
    ((status == 0)) || return $status

    if [[ -n "$password" && "$password" == "$password_confirmation" ]]; then
      return 0
    elif [[ -z "$password" ]]; then
      notice "$(omarchy_form_text setupForm.passwordBlank)" 1
    else
      notice "$(omarchy_form_text setupForm.passwordMismatch)" 1
    fi
  done
}

# Only ISO configurators from before omarchy-setup-git still call this.
# Both fields are skippable with Return, so an empty value is a real answer and
# only Esc/Ctrl+C end the prompt early.
omarchy_prompt_identity() {
  local status
  full_name=$(gum input --placeholder "Used for git authentication (hit return to skip)" --prompt.foreground="#845DF9" --prompt "Full name> ") && status=0 || status=$?
  ((status == 0)) || return $status
  email_address=$(gum input --placeholder "Used for git authentication (hit return to skip)" --prompt.foreground="#845DF9" --prompt "Email address> ") && status=0 || status=$?
  return $status
}

# Lowercase letters and digits, every other run of characters one dash, none at
# either end: "Dell Inc." is "dell-inc".
omarchy_hostname_slug() {
  sed -E 's/[^a-z0-9]+/-/g; s/^-+//; s/-+$//' <<<"${1,,}"
}

# The machine's maker and model, "dell xps14", from the firmware's DMI tables,
# or from the device tree on ARM machines that have none ("Apple MacBook Pro
# (14-inch, M2 Pro, 2023)"). The model is its first two words run together,
# which is the name people know: XPS 14 9440, EliteBook 840 G10 Notebook PC,
# Laptop 13 (AMD Ryzen 7040Series). Virtual machines are "vm", and placeholders
# from boards nobody filled in are nothing.
omarchy_hardware_name() {
  local dmi=${OMARCHY_DMI_DIR:-/sys/class/dmi/id} tree=${OMARCHY_DEVICE_TREE_MODEL:-/proc/device-tree/model}
  local vendor="" model="" maker first words

  if [[ -r $dmi/sys_vendor ]]; then
    vendor=$(<"$dmi/sys_vendor")
    # Lenovo's product_name is a part number (21KC003FUS); the name on the lid
    # is its product_version.
    if [[ ${vendor,,} == "lenovo" ]]; then
      model=$(cat "$dmi/product_version" 2>/dev/null) || model=""
    else
      model=$(cat "$dmi/product_name" 2>/dev/null) || model=""
    fi
  elif [[ -r $tree ]]; then
    model=$(tr -d '\0' <"$tree")
    vendor=${model%% *}
    model=${model#"$vendor"}
  fi

  case "${vendor,,} ${model,,}" in
    *qemu* | *virtualbox* | *vmware* | *"virtual machine"* | *kvm* | *parallels* | *bochs* | "xen "*)
      echo vm
      return
      ;;
  esac
  case ${vendor,,} in *"to be filled"* | *"system manufacturer"* | *"default string"* | *"not applicable"*) vendor="" ;; esac
  case ${model,,} in *"to be filled"* | *"system product name"* | *"default string"* | *"not applicable"*) model="" ;; esac

  first=$(omarchy_hostname_slug "${vendor%% *}")
  case $first in
    asustek) maker=asus ;;
    micro-star) maker=msi ;;
    hewlett-packard) maker=hp ;;
    *) maker=$first ;;
  esac

  # Drop what's in parentheses, and the maker's name where the model repeats
  # it (HP EliteBook, ASUS Zenbook).
  read -ra words <<<"$(omarchy_hostname_slug "$(sed -E 's/\([^)]*\)//g' <<<"$model")" | tr - ' ')"
  [[ -n ${words[0]:-} && (${words[0]} == "$maker" || ${words[0]} == "$first") ]] && words=("${words[@]:1}")
  model="${words[0]:-}${words[1]:-}"

  echo "${maker:0:12} ${model:0:16}"
}

# The hostname, made from the owner and the machine (dhh-dell-xps14) rather
# than asked for; Setup > Network > Hostname changes it after install.
omarchy_generate_hostname() {
  local hardware
  hardware=$(omarchy_hardware_name)
  [[ -n ${hardware// /} ]] || hardware=$OMARCHY_HOSTNAME_DEFAULT
  hostname=$(omarchy_hostname_slug "${username:0:30} $hardware")
  [[ $hostname =~ $OMARCHY_HOSTNAME_PATTERN ]] || hostname=$OMARCHY_HOSTNAME_DEFAULT
}

# A fresh machine often hasn't joined a network yet, so the geo guess fails
# often; guard it or a `set -e` caller dies before the picker opens.
#
# The picker is always gum filter, so a city can be typed. The guess leads the
# list with the search left empty: Enter takes it, and the first key typed
# searches every zone. Neither --value nor --selected does this. --value puts
# the guess in the search, so typing "london" searches "Europe/Amsterdamlondon".
# At limit 1, --selected prints that entry even after another one was picked.
