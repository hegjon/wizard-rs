TRY_SCREEN="${TRY_SCREEN:-/run/omarchy-try/console}"

try_console() {
  local size drawn="" rows cols logo_h top pad text tpad line screen i tries=0

  [[ -w $TRY_CONSOLE ]] || return 1
  i18n_console_font "$TRY_CONSOLE"
  size=$(stty size 2>/dev/null <"$TRY_CONSOLE") || return 1
  logo_h=$(wc -l <"$LOGO_PATH")
  text=$(t start.starting)
  # The kernel's framebuffer console takes a console over only once the screen
  # shows it in text mode, which is this switch (fbcon's deferred takeover),
  # and sets its own grid then. The size read before can be the placeholder
  # console's, which put the logo in the top left corner in QEMU. So the screen
  # is drawn again, once, if the size changes in the half second after.
  while true; do
    rows=${size% *} cols=${size#* }
    [[ $rows =~ ^[0-9]+$ && $cols =~ ^[0-9]+$ ]] || return 1
    top=$(((rows - logo_h - 2) / 2)); (( top < 0 )) && top=0
    pad=$(((cols - LOGO_WIDTH) / 2)); (( pad < 0 )) && pad=0
    tpad=$(((cols - $(display_width "$text")) / 2)); (( tpad < 0 )) && tpad=0
    # Tokyo Night's background, green and text, as kmscon draws them.
    screen=$(
      i=0
      printf '\033]P01a1b26\033]P29ece6a\033]P7a9b1d6'
      printf '\033[0m\033[?25l\033[H\033[2J'
      while IFS= read -r line; do
        printf '\033[%d;%dH\033[32m%s' "$((top + 1 + i))" "$((pad + 1))" "$line"
        (( ++i ))
      done <"$LOGO_PATH"
      printf '\033[%d;%dH\033[0m%s' "$((top + logo_h + 2))" "$((tpad + 1))" "$text"
    )
    # Once switched, the screen is on its console whatever this draw does.
    if ! printf '%s' "$screen" >"$TRY_CONSOLE"; then
      [[ -n $drawn ]]
      return
    fi
    mkdir -p "${TRY_SCREEN%/*}" && printf '%s' "$screen" >"$TRY_SCREEN"
    [[ -n $drawn ]] && return 0
    drawn=$size
    # The console the installer runs on, tty1 or one it was started on by
    # hand, for a Try that cannot start to go back to.
    TRY_BACK_VT=$(fgconsole 2>/dev/null) || TRY_BACK_VT=1
    chvt "$TRY_VT"
    while (( tries++ < 10 )); do
      sleep 0.05
      size=$(stty size 2>/dev/null <"$TRY_CONSOLE") || return 0
      [[ $size != "$drawn" ]] && continue 2
    done
    return 0
  done
}

# Picked on the welcome: Try Omarchy from the medium (omarchy-try), by a soft
# reboot that ends this installer. Returns only when Try could not start,
# after saying why, for the welcome to be shown again.
start_try() {
  local error on_console=false

  # The installer's own screen only when the starting console cannot be had:
  # drawn first, it showed for a moment, its logo at the top, before the
  # switch to the centred one.
  try_console 2>/dev/null && on_console=true
  $on_console || step "$(t start.starting)"
  if error=$(omarchy-try 2>&1 >/dev/null); then
    # The soft reboot is under way, and it ends this installer with the
    # rest of the live system. Returning would start an install. Wait in
    # bash alone: a program started now loads from the stick while the live
    # system shuts down and reads it, and one still loading when its SIGTERM
    # comes holds the session up 5 s and fails it, which carries into Try.
    # The coprocess is bash forked, and waits on a pipe nobody writes.
    coproc { read -r _; }
    while true; do wait; done
  fi
  # Back to the console the installer runs on.
  $on_console && chvt "${TRY_BACK_VT:-1}"
  step "$(t start.failed)"
  say "$error"
  echo
  gum choose "$(t common.back)" >/dev/null || true
}

# STEP 0: LANGUAGE
#
# Every Omarchy language is offered. One with a catalog here also switches the
# installer; the rest, in scripts the console font cannot draw, are listed by
# their English name and only set the installed system's language.

LANGUAGES_JSON="${LANGUAGES_JSON:-$OMARCHY_PATH/default/i18n/locales.json}"

# A preset ISO (--preset) answers any of the language, the keyboard (a label
# of the setup form's list) and the timezone, and does not ask for those.
PRESET_FILE="${PRESET_FILE:-$OMARCHY_ISO_SHARE/preset.json}"
switch_to_kmscon() {
  local resume_stage=$1
  # Outside the kmscon tty1 started, by hand on another VT, nothing would
  # start it again: carry on in this one.
  kmscon_save_answers resume_stage language keyboard keyboard_label keyboard_input_method \
    keyboard_xkb_layout defer_provisioning timezone username password password_hash hostname || return 0
  exit $KMSCON_SWITCH
}

# Ctrl+C on the first screen offers to prepare the machine for another owner.
# Confirm it before committing, so an accidental Ctrl+C doesn't silently switch
# the whole install.
confirm_prepare_for_another_owner() {
  clear_logo
  echo
  say "$(t owner.title)"
  say --foreground 8 "$(t owner.detail)"
  echo
  gum confirm --affirmative "$(t owner.yes)" --negative "$(t owner.no)" "$(t owner.prompt)"
}

# The user step. Deferred-provisioning installs skip it entirely — the machine's first owner
# picks their keyboard and creates their user in the first-boot setup, so the
# operator sets nothing user-specific.

user_form() {
  step "$(t keyboard.intro)"

  # Each prompt reports 0 (set), OMARCHY_FORM_BACK (Esc), or OMARCHY_FORM_SIGNAL
  # (Ctrl+C). Both non-zero cases unwind to user_step, which decides what they
  # mean here; the form itself never aborts.
  if [[ -n $preset_timezone ]]; then
    timezone=$preset_timezone
  else
    omarchy_prompt_timezone || return $?
  fi
  omarchy_prompt_username || return $?
  omarchy_prompt_password || return $?

  # Hash the password with SHA-512 crypt ($6$), which is what openssl passwd offers
  password_hash=$(printf '%s' "$password" | openssl passwd -6 -stdin)

  omarchy_generate_hostname
}

# Returns 0 on confirmed account details, or as soon as the keyboard screen
# arms deferred provisioning.
user_step() {
  local status

  while true; do
    user_form && status=0 || status=$?
    if ((status != 0)); then
      # Esc unwinds to the start of the form. Ctrl+C has no side channel in the
      # user step (only the keyboard and disk screens give it a meaning), so it
      # keeps its long-standing behaviour of ending the install.
      ((status == OMARCHY_FORM_BACK)) || abort
      keyboard_form
      $defer_provisioning && return 0
      continue
    fi

    # The answers the user gave; what the ISO presets is not theirs to check,
    # and a username and password alone need no second look.
    [[ -n $preset_language && -n $preset_keyboard && -n $preset_timezone ]] && break

    # The region the timezone settles, from the orchestrator's own lookup.
    # Global installs keep the summary exactly as it was.
    region=$(cd "$OMARCHY_ISO_SHARE" && python -m orchestrator.region "$timezone") || region="global"

    # Tab-separated, as layouts have commas ("Chinese (Simplified, Pinyin)").
    # Add manual padding since gum table -p doesn't respect padding
    {
      printf '%s\t%s\n' "$(t summary.field)" "$(t summary.value)"
      [[ -n $preset_language ]] || printf '%s\t%s\n' "$(t summary.language)" "$(language_label "$language")"
      [[ -n $preset_keyboard ]] || printf '%s\t%s\n' "$(t summary.keyboard)" "${keyboard_label:-$keyboard}"
      [[ -n $preset_timezone ]] || printf '%s\t%s\n' "$(t summary.timezone)" "$timezone"
      [[ $region == "global" ]] || printf '%s\t%s\n' "$(t summary.region)" "$region"
      printf '%s\t%s\n' "$(t summary.username)" "$username"
      printf '%s\t%s\n' "$(t summary.password)" "$(printf "%${#password}s" | tr ' ' '*')"
    } | gum table -s $'\t' -p | sed "s/^/${PADDING_LEFT_SPACES}/"

    echo
    if gum confirm --affirmative "$(t common.yes)" --negative "$(t common.change)" "$(t summary.prompt)"; then
      break
    else
      # Every answer on the summary can be changed, the language first.
      language_form
      $defer_provisioning && return 0
      keyboard_form
      $defer_provisioning && return 0
    fi
  done
}

# STEP 3: DISK

to_gb() {
  awk -v bytes="$1" 'BEGIN {printf "%.1fGB", bytes/1024/1024/1024}'
}

# The ISO build records its architecture and, on aarch64, the kernel the image
# boots and installs (see build-iso.sh). One aarch64 image serves every board.
iso_arch=$(cat /root/omarchy_arch 2>/dev/null || uname -m)
if [[ $iso_arch == aarch64 && ! -s /root/omarchy_kernel ]]; then
  echo "Error: this aarch64 ISO does not record the kernel it was built with" >&2
  exit 1
fi

# T2 Macs need their own kernel for keyboard/wifi drivers. aarch64 images are
# built for one platform kernel (linux-omarchy today), recorded by the
# build, and nothing else boots.
iso_kernel=$(cat /root/omarchy_kernel 2>/dev/null || true)
detect_kernel() {
  if [[ $iso_arch == aarch64 ]]; then
    echo "$iso_kernel"
  elif lspci -nn 2>/dev/null | grep -q "106b:180[12]"; then
    echo "linux-t2"
  else
    echo "linux-omarchy"
  fi
}

# Limine's UEFI binary and the package mirrors follow the architecture. The
# mirror lines are pasted into the JSON heredocs below, which do not reprocess
# a variable's value: $repo/$arch stay literal here without backslashes.
if [[ $iso_arch == aarch64 ]]; then
  limine_efi_binary="limine_aa64.efi"
  archinstall_custom_servers='            {"url": "https://arm-mirror.omarchy.org/$arch/$repo"}'
else
  limine_efi_binary="limine_x64.efi"
  archinstall_custom_servers='            {"url": "https://mirror.omarchy.org/$repo/os/$arch"},
            {"url": "https://mirror.rackspace.com/archlinux/$repo/os/$arch"},
            {"url": "https://geo.mirror.pkgbuild.com/$repo/os/$arch"}'
fi

# Save the account details the installer consumes as archinstall credentials,
# the LUKS passphrase among them. The git identity is asked for after first
# login rather than here.
# Deferred-provisioning installs defer the user to first boot: no credentials, and the
# orchestrator generates a throwaway LUKS passphrase itself.
write_user_files() {
  if $defer_provisioning; then
    cat <<-_EOF_ >user_credentials.json
{
    "users": []
}
_EOF_
    return
  fi

  local password_escaped password_hash_escaped username_escaped
  password_escaped=$(echo -n "$password" | jq -Rsa)
  password_hash_escaped=$(echo -n "$password_hash" | jq -Rsa)
  username_escaped=$(echo -n "$username" | jq -Rsa)

  cat <<-_EOF_ >user_credentials.json
{
    "encryption_password": $password_escaped,
    "root_enc_password": $password_hash_escaped,
    "users": [
        {
            "enc_password": $password_hash_escaped,
            "groups": [],
            "sudo": true,
            "username": $username_escaped
        }
    ]
}
_EOF_
}

# Show what a dry run would have written, then leave no trace behind.
print_dry_run_files() {
  echo -e "User Configuration:"
  cat user_configuration.json

  echo -e "\n\nUser Credentials:"
  cat user_credentials.json

  rm -f user_configuration.json user_credentials.json
}

# Shared error screen for every "can't fit Omarchy here" outcome of the
# partition install. Offers the partition tool as the meaningful second
# action so users have a way to actually fix the situation.
