preset() {
  jq -r --arg field "$1" '.[$field] // empty' "$PRESET_FILE" 2>/dev/null || true
}
preset_language=$(preset language)
preset_keyboard=$(preset keyboard)
preset_timezone=$(preset timezone)
language=${preset_language:-en}

# The setup form takes its language and defaults from the language picked here:
# the layout that goes with it, and its country's capital for when the network
# cannot guess a timezone. A language with no single country (English, Arabic,
# Swahili, Tamil) falls back to UTC: with no fallback the form opens a search,
# where Enter takes the first zone, Africa/Abidjan.
LANGUAGE_DEFAULTS="${LANGUAGE_DEFAULTS:-$OMARCHY_ISO_SHARE/language-defaults.json}"

language_default() {
  jq -r --arg code "$language" --arg field "$1" '.[$code][$field] // empty' "$LANGUAGE_DEFAULTS" 2>/dev/null
}

set_form_language() {
  # The form's text comes from Omarchy's catalogs, which have every language;
  # on a console that cannot draw this one it stays English like the rest.
  OMARCHY_FORM_LANGUAGE=$language
  i18n_translated "$language" || OMARCHY_FORM_LANGUAGE=en
  OMARCHY_FORM_KEYBOARD_DEFAULT=$(language_default keyboard)
  OMARCHY_FORM_KEYBOARD_DEFAULT=${OMARCHY_FORM_KEYBOARD_DEFAULT:-English (US)}
  OMARCHY_FORM_TIMEZONE_FALLBACK=$(language_default timezone)
  OMARCHY_FORM_TIMEZONE_FALLBACK=${OMARCHY_FORM_TIMEZONE_FALLBACK:-UTC}
  export OMARCHY_FORM_LANGUAGE OMARCHY_FORM_KEYBOARD_DEFAULT OMARCHY_FORM_TIMEZONE_FALLBACK
}

language_label() {
  local field=englishName
  i18n_translated "$1" && field=name
  jq -r --arg code "$1" --arg field "$field" '.[$code][$field] // $code' "$LANGUAGES_JSON" 2>/dev/null || printf '%s' "$1"
}

# "label<TAB>code" rows, current language first and the rest alphabetical by what is shown.
language_rows() {
  local translated code
  # Native names only for catalogs this console can draw: a CJK name would be
  # boxes on the plain console, so there Chinese is listed by its English name.
  translated=$(for code in $(cd "$OMARCHY_ISO_I18N_DIR" && printf '%s\n' *.json | sed 's/\.json$//'); do
    i18n_translated "$code" && printf '%s\n' "$code"
  done | jq -R . | jq -sc .)
  jq -r --argjson translated "$translated" --arg selected "$language" '
    to_entries
    | map({code: .key, label: (if (.key | IN($translated[])) then .value.name else .value.englishName end)})
    | sort_by(.code != $selected, (.label | sub("^Í"; "I") | sub("^Č"; "C") | ascii_downcase))
    | .[] | "\(.label)\t\(.code)"
  ' "$LANGUAGES_JSON"
}

# The first screen of the install, so it carries the intro and the hidden
# Ctrl+C entry into deferred provisioning; before a language is picked they
# read in English.
# Callers re-check defer_provisioning after this returns.
language_form() {
  local choice status rows

  if [[ -z $preset_language && -r $LANGUAGES_JSON ]]; then
    while true; do
      clear_logo
      echo
      say "$(t keyboard.intro)"
      say --foreground 8 "$(t keyboard.anotherOwner)"
      echo
      # Keep the default first and the search empty, as on the timezone picker.
      # gum filter returns the label; map it back to its language code below.
      rows=$(language_rows)
      choice=$(cut -f1 <<<"$rows" | gum filter --height 10 \
        --header "$(t language.header)") && status=0 || status=$?
      if ((status == 0)) && [[ -n $choice ]]; then
        choice=$(awk -F '\t' -v label="$choice" '$1 == label {print $2; exit}' <<<"$rows")
        [[ -n $choice ]] && break
      fi

      # shellcheck disable=SC2154 # set by setup-form.sh, which comes from Omarchy
      if ((status == OMARCHY_FORM_SIGNAL)) && confirm_prepare_for_another_owner; then
        defer_provisioning=true
        return 0
      fi
      # Esc, or a declined Ctrl+C: nothing precedes the first screen, so ask again.
    done
    language=$choice
  fi

  i18n_load "$language"
  set_form_language
}

# STEP 1: KEYBOARD LAYOUT

keyboard_form() {
  local status

  while true; do
    # A preset keyboard is the setup form's row of that label, loaded below
    # like a picked one, so the disk password is typed under it.
    if [[ -n $preset_keyboard ]]; then
      # shellcheck disable=SC2154 # set by setup-form.sh, which comes from Omarchy
      IFS='|' read -r keyboard_label keyboard keyboard_input_method keyboard_xkb_layout < <(
        printf '%s\n' "$OMARCHY_KEYBOARD_LAYOUTS" | awk -F'|' -v c="$preset_keyboard" '$1==c{print; exit}')
      keyboard_input_method=${keyboard_input_method:-none}
      break
    fi

    # Under the heading of the language before it and the account steps
    # after it, so the screen does not shift from one to the next.
    step "$(t keyboard.intro)"
    if ! i18n_translated "$language"; then
      # English on purpose: there is no catalog for this language to say it in.
      say --foreground 8 "The installer stays in English. Omarchy will be in $(language_label "$language") once installed."
      echo
    fi

    omarchy_prompt_keyboard && status=0 || status=$?
    ((status == 0)) && break

    # Esc means "back", to the language picker, which can arm deferred provisioning.
    # shellcheck disable=SC2154 # set by setup-form.sh, which comes from Omarchy
    if ((status == OMARCHY_FORM_BACK)); then
      language_form
      $defer_provisioning && return 0
      continue
    fi

    ((status == OMARCHY_FORM_SIGNAL)) && continue
    abort
  done

  # Only attempt to load keyboard layout if we're on a real console
  # loadkeys only works on Linux virtual consoles (tty), not in terminal emulators
  if [[ $(tty 2>/dev/null) == "/dev/tty"* ]]; then
    loadkeys "$keyboard" 2>/dev/null
  fi

  # kmscon reads keys through XKB and picks its font once, at its start:
  # relaunch it with the layout just picked so the password is typed under the
  # layout it will be entered with at boot, and with the Han forms of a
  # language picked again on the way back (Chinese, then Japanese).
  if [[ ${OMARCHY_KMSCON:-} == 1 ]] &&
    [[ $(omarchy_keymap_xkb "$keyboard") != "${OMARCHY_KMSCON_XKB:-}" ||
      $(omarchy_kmscon_face "$language") != "${OMARCHY_KMSCON_FACE:-}" ]]; then
    switch_to_kmscon user
  fi
}

# ── kmscon handoff ──────────────────────────────────────────────────────────
#
# .automated_script.sh runs the configurator inside kmscon, which takes its
# keyboard layout and font once, at its start. To change either, the
# configurator saves the answers so far and exits 75; .automated_script.sh
# starts kmscon again, which runs the installer from the saved stage.

KMSCON_SWITCH=75
# The runtime's launcher, for the layout and font kmscon would start with.
KMSCON_LIB="${KMSCON_LIB:-/usr/share/omarchy-iso/kmscon.sh}"
[[ -r $KMSCON_LIB ]] || KMSCON_LIB="$OMARCHY_PATH/install/provisioning/kmscon.sh"
# shellcheck disable=SC1090
source "$KMSCON_LIB"
# shellcheck source=SCRIPTDIR/../usr/share/omarchy-iso/kmscon-session.sh
source "$OMARCHY_ISO_SHARE/kmscon-session.sh"

