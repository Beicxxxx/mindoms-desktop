#!/usr/bin/env bash
# Source checks required by the specs. Fails the build on any violation.
#
#  P0X-04a  No global non-low-level hooks (they load a DLL into every GUI process, games included).
#  P0X-05b  No credential or logon APIs (M1 uses the Windows lock screen only).
#  P0X-01d  Every call that deletes or recycles files carries a PROTECT-CHECKED note (same line or
#           up to 3 lines above) saying how it
#           goes through mindoms_core::protect, or why it only touches Mindoms's own files.
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
src=$(find crates -name '*.rs' -not -path '*/target/*')

# P0X-04a: SetWindowsHookEx is only allowed with WH_KEYBOARD_LL / WH_MOUSE_LL.
bad_hooks=$(grep -nE '\bWH_(CBT|CALLWNDPROC|CALLWNDPROCRET|GETMESSAGE|SHELL|KEYBOARD|MOUSE|MSGFILTER|SYSMSGFILTER|DEBUG|FOREGROUNDIDLE|JOURNALRECORD|JOURNALPLAYBACK)\b' $src || true)
if [[ -n "$bad_hooks" ]]; then
  echo "error: global non-low-level hook types are forbidden (P0X-04a):"
  echo "$bad_hooks"
  fail=1
fi

# P0X-05b: credential and logon APIs.
bad_cred=$(grep -nE '\b(LogonUser[AW]?|LsaLogonUser|CredUIPromptForCredentials[AW]?|CredUIPromptForWindowsCredentials[AW]?|CredRead[AW]?|CredWrite[AW]?|SspiPromptForCredentials[AW]?|LsaRegisterLogonProcess)\b' $src || true)
if [[ -n "$bad_cred" ]]; then
  echo "error: credential and logon APIs are forbidden in M1 (P0X-05b):"
  echo "$bad_cred"
  fail=1
fi

# P0X-01d: delete / recycle call sites.
pattern='\b(SHFileOperation[AW]?|IFileOperation|DeleteFile[AW]?|RemoveDirectory[AW]?|SHEmptyRecycleBin[AW]?|remove_file|remove_dir|remove_dir_all|DeleteItem|DeleteItems)\b'
echo "Delete call sites (P0X-01d):"
while IFS= read -r hit; do
  [[ -z "$hit" ]] && continue
  file=${hit%%:*}
  rest=${hit#*:}
  line=${rest%%:*}
  prev=$((line > 3 ? line - 3 : 1))
  if sed -n "${prev},${line}p" "$file" | grep -q 'PROTECT-CHECKED'; then
    echo "  ok      $file:$line"
  else
    echo "  MISSING $file:$line  (add a PROTECT-CHECKED note on this line or one of the 3 lines above)"
    fail=1
  fi
done < <(grep -nE "$pattern" $src | grep -vE '^\S+:[0-9]+:\s*//' || true)

exit $fail
