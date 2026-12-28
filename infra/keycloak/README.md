# Keycloak: the realm and the common passwords

`realm-kubesec.json` is the one realm export, for every stack. Its `passwordPolicy` names
`common-passwords.txt`, so both files are mounted together (docs/decisions.md D-300, D-301).

## common-passwords.txt

46,825 passwords that nobody may choose: every entry of 12 characters or more (shorter ones are refused
by the length), in lower case, sorted, from two public lists of leaked passwords.

| List | Entries | Of 12 or more | Origin and terms |
|---|---|---|---|
| `xato-net-10-million-passwords-1000000.txt` | the 1,000,000 most used | 46,146 | Mark Burnett's ten million passwords, 2015, "released to the public domain" ([his page](https://web.archive.org/web/20150211131735/https://xato.net/passwords/ten-million-passwords/)) |
| `100k-most-used-passwords-NCSC.txt` | the 100,000 most used | 1,197, of them 679 new | The UK's National Cyber Security Centre, from Have I Been Pwned, which asks for no licence or attribution for Pwned Passwords ([API page](https://haveibeenpwned.com/API/v3)) |

Both were taken from [SecLists](https://github.com/danielmiessler/SecLists), `Passwords/Common-Credentials`,
commit `9d4bac77227046b9dfb13f9caa4e5f0f96377e09`, on 2026-12-28. SecLists has the MIT licence; its text is in
`licenses/SecLists-LICENSE`. The lists hold passwords only, no accounts.

To make it again (`$c` is the directory of that commit's two files):

```sh
cat "$c/xato-net-10-million-passwords-1000000.txt" "$c/100k-most-used-passwords-NCSC.txt" | tr -d '\r' |
  LC_ALL=C.UTF-8 awk '{ l = tolower($0) } length(l) >= 12 { print l }' | LC_ALL=C sort -u > common-passwords.txt
sha256sum common-passwords.txt # 51e6ba2af6d865bb45a9db02c315440407cc2f1e74241badd965184607018b0d
```

If the rule's length ever goes below 12, make the list again with that length. Keycloak wants the entries in
lower case and compares without regard to case.
