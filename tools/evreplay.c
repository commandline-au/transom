/* evreplay: plays back a `libinput record` file through a uinput device, for
 * Transom, which has no Python (libinput's own `libinput replay` is Python).
 *
 *   evreplay RECORDING.yml [SECONDS]
 *
 * Creates a device with the recording's name, IDs, event codes, axes and
 * properties, prints its event node ("node /dev/input/eventN"), waits
 * SECONDS (default 3: time to start `libinput debug-events --device` on
 * it), then replays the events at their recorded times. Only the first
 * device of a recording is used. The kernel fuzz of the position axes is
 * taken from the recording's LIBINPUT_FUZZ_xx udev properties, as libinput
 * read it on the original machine.
 *
 * Built statically (tools/tb exec gcc -O2 -static -o /work/evreplay
 * /src/tools/evreplay.c); used by tests/vm/manual/tp-replay.ini.
 */
#include <dirent.h>
#include <fcntl.h>
#include <linux/uinput.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <time.h>
#include <unistd.h>

struct ev { long sec, usec; int type, code, value; };

static void die(const char *m) { perror(m); exit(1); }

static int list(const char *s, int *out, int max) {
    int n = 0;
    const char *p = strchr(s, '[');
    if (!p) return 0;
    p++;
    while (*p && *p != ']' && n < max) {
        char *end;
        long v = strtol(p, &end, 10);
        if (end == p) { p++; continue; }
        out[n++] = (int)v;
        p = end;
    }
    return n;
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: evreplay RECORDING.yml [SECONDS]\n"); return 2; }
    FILE *f = fopen(argv[1], "r");
    if (!f) die(argv[1]);
    int wait = argc > 2 ? atoi(argv[2]) : 3;
    char line[512], name[UINPUT_MAX_NAME_SIZE] = "evreplay";
    int id[4] = {0}, keys[768], nkeys = 0, abscodes[64], nabs = 0, props[32], nprops = 0;
    int absinfo[ABS_CNT][5];
    int fuzz[ABS_CNT];
    memset(absinfo, 0, sizeof absinfo);
    memset(fuzz, 0, sizeof fuzz);
    int section = 0; /* 1 codes, 2 absinfo, 3 events */
    size_t nev = 0, cap = 4096;
    struct ev *evs = malloc(cap * sizeof *evs);
    while (fgets(line, sizeof line, f)) {
        char *t = line;
        while (*t == ' ') t++;
        if (*t == '#') continue;
        if (!strncmp(t, "name:", 5) && section < 3) {
            char *q = strchr(t, '"');
            if (q) { char *e = strchr(q + 1, '"'); if (e) { *e = 0; snprintf(name, sizeof name, "%s", q + 1); } }
        } else if (!strncmp(t, "id:", 3)) list(t, id, 4);
        else if (!strncmp(t, "codes:", 6)) section = 1;
        else if (!strncmp(t, "absinfo:", 8)) section = 2;
        else if (!strncmp(t, "properties: [", 13)) { nprops = list(t, props, 32); section = 0; }
        else if (!strncmp(t, "- LIBINPUT_FUZZ_", 16)) {
            unsigned code; int v;
            if (sscanf(t + 16, "%x=%d", &code, &v) == 2 && code < ABS_CNT) fuzz[code] = v;
        } else if (!strncmp(t, "events:", 7)) section = 3;
        else if (section == 1 && (t[0] == '1' || t[0] == '3') && t[1] == ':') {
            if (t[0] == '1') nkeys = list(t, keys, 768); else nabs = list(t, abscodes, 64);
        } else if (section == 2 && t[0] >= '0' && t[0] <= '9') {
            int code = atoi(t), v[5] = {0};
            if (code >= 0 && code < ABS_CNT && list(t, v, 5) == 5) memcpy(absinfo[code], v, sizeof v);
        } else if (section == 3 && !strncmp(t, "- [", 3)) {
            struct ev e;
            if (sscanf(t, "- [ %ld, %ld, %d, %d, %d]", &e.sec, &e.usec, &e.type, &e.code, &e.value) == 5) {
                if (nev == cap) evs = realloc(evs, (cap *= 2) * sizeof *evs);
                evs[nev++] = e;
            }
        } else if (section == 3 && !strncmp(t, "- node:", 7) && nev) break; /* a second device */
    }
    fclose(f);

    int fd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);
    if (fd < 0) die("/dev/uinput");
    ioctl(fd, UI_SET_EVBIT, EV_SYN);
    if (nkeys) ioctl(fd, UI_SET_EVBIT, EV_KEY);
    for (int i = 0; i < nkeys; i++) ioctl(fd, UI_SET_KEYBIT, keys[i]);
    if (nabs) ioctl(fd, UI_SET_EVBIT, EV_ABS);
    for (int i = 0; i < nprops; i++) ioctl(fd, UI_SET_PROPBIT, props[i]);
    for (int i = 0; i < nabs; i++) {
        int c = abscodes[i];
        struct uinput_abs_setup a = {0};
        a.code = c;
        a.absinfo.minimum = absinfo[c][0];
        a.absinfo.maximum = absinfo[c][1];
        a.absinfo.fuzz = fuzz[c] ? fuzz[c] : absinfo[c][2];
        a.absinfo.flat = absinfo[c][3];
        a.absinfo.resolution = absinfo[c][4];
        ioctl(fd, UI_SET_ABSBIT, c);
        if (ioctl(fd, UI_ABS_SETUP, &a) < 0) die("UI_ABS_SETUP");
    }
    struct uinput_setup s = {0};
    s.id.bustype = id[0]; s.id.vendor = id[1]; s.id.product = id[2]; s.id.version = id[3];
    snprintf(s.name, sizeof s.name, "%s", name);
    if (ioctl(fd, UI_DEV_SETUP, &s) < 0) die("UI_DEV_SETUP");
    if (ioctl(fd, UI_DEV_CREATE) < 0) die("UI_DEV_CREATE");
    char sys[64], path[160];
    if (ioctl(fd, UI_GET_SYSNAME(sizeof sys), sys) >= 0) {
        snprintf(path, sizeof path, "/sys/devices/virtual/input/%s", sys);
        usleep(300000);
        DIR *d = opendir(path);
        struct dirent *de;
        while (d && (de = readdir(d)))
            if (!strncmp(de->d_name, "event", 5)) printf("node /dev/input/%s\n", de->d_name);
        if (d) closedir(d);
    }
    printf("%zu events from %s, starting in %d s\n", nev, name, wait);
    fflush(stdout);
    sleep(wait);

    struct timespec t0;
    clock_gettime(CLOCK_MONOTONIC, &t0);
    for (size_t i = 0; i < nev; i++) {
        long long due = evs[i].sec * 1000000LL + evs[i].usec;
        for (;;) {
            struct timespec now;
            clock_gettime(CLOCK_MONOTONIC, &now);
            long long el = (now.tv_sec - t0.tv_sec) * 1000000LL + (now.tv_nsec - t0.tv_nsec) / 1000;
            if (el >= due) break;
            usleep(due - el > 20000 ? 20000 : due - el);
        }
        struct input_event ie = {0};
        ie.type = evs[i].type; ie.code = evs[i].code; ie.value = evs[i].value;
        if (write(fd, &ie, sizeof ie) != sizeof ie) die("write");
    }
    printf("replayed\n");
    fflush(stdout);
    sleep(1);
    ioctl(fd, UI_DEV_DESTROY);
    return 0;
}
