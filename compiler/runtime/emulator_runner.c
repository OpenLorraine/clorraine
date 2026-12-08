/*
 * The guest-side success oracle for a verified FS-UAE run.
 *
 * A directory-drive startup script cannot prove success on its own: a program
 * that returns a failure code still lets the next script line run, and FailAt
 * is unavailable on a bare directory drive. This wrapper records the
 * program's return code in clorraine-rc.txt and writes clorraine-status.txt
 * only when the return code is zero. The host therefore sees an unambiguous
 * pair: rc 0 plus status "ok" on success, and no status on any failure.
 *
 * On Kickstart 2.0 and later the wrapper runs the program itself through
 * SystemTagList. Kickstart 1.3 has no SystemTagList, so there (built with
 * CLORRAINE_RUNNER_13) the startup script runs the program as its own line,
 * between `runner failat`, which raises the script's fail level as FailAt
 * does, and `runner record`, which reads the program's return code from the
 * CLI, where it stays until the next command ends.
 *
 * The wrapper always returns zero, so the startup script never depends on an
 * AmigaDOS failure level. The program's own output is redirected to
 * clorraine-result.txt and is read by the host before the private run is
 * removed.
 */
#include <dos/dosextens.h>
#include <proto/dos.h>
#include <proto/exec.h>
#include <stdio.h>
#include <string.h>

/* Write the return-code marker, and the status marker for a zero code. */
static void record(LONG rc)
{
    FILE *f = fopen("CNEXT:clorraine-rc.txt", "w");
    if (f) {
        fprintf(f, "%ld\n", (long)rc);
        fclose(f);
    }
    if (rc == 0) {
        f = fopen("CNEXT:clorraine-status.txt", "w");
        if (f) {
            fputs("ok\n", f);
            fclose(f);
        }
    }
}

int main(int argc, char **argv) {
#ifdef CLORRAINE_RUNNER_13
    struct Process *self = (struct Process *)FindTask(NULL);
    struct CommandLineInterface *cli =
        (struct CommandLineInterface *)BADDR(self->pr_CLI);

    if (cli == NULL || argc != 2) {
        return 0;
    }
    if (strcmp(argv[1], "failat") == 0) {
        /* Above any return code, so the script runs `record` after a fault. */
        cli->cli_FailLevel = 1000;
    } else if (strcmp(argv[1], "record") == 0) {
        record(cli->cli_ReturnCode);
    }
    return 0;
#else
    (void)argc;
    (void)argv;
    record(SystemTagList("CNEXT:program >CNEXT:clorraine-result.txt", NULL));
    return 0;
#endif
}
