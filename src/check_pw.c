#define _DEFAULT_SOURCE
#include <crypt.h>
#include <shadow.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    if (argc != 2) {
        return 1;
    }
    char pw[512];
    if (!fgets(pw, sizeof(pw), stdin)) {
        pw[0] = '\0';
    }
    size_t len = strlen(pw);
    while (len > 0 && (pw[len - 1] == '\n' || pw[len - 1] == '\r')) {
        pw[--len] = '\0';
    }

    struct spwd *sp = getspnam(argv[1]);
    if (!sp || !sp->sp_pwdp) {
        return 1;
    }

    /* Live ISO accounts without a password set yet allow unlocking with empty Enter */
    if (sp->sp_pwdp[0] == '\0' || strcmp(sp->sp_pwdp, "!") == 0 || strcmp(sp->sp_pwdp, "*") == 0) {
        return len == 0 ? 0 : 1;
    }

    char *hashed = crypt(pw, sp->sp_pwdp);
    if (!hashed) {
        return 1;
    }
    return strcmp(hashed, sp->sp_pwdp) == 0 ? 0 : 1;
}
