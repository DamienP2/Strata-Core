// Le pont du Core vers Intel Media Transport Library (MTL) : ST 2110-20 (vidéo
// non compressée, en v210), ST 2110-22 (vidéo compressée JPEG XS, par le greffon
// SVT-JPEG-XS de MTL), ST 2110-30 (son PCM) et ST 2110-40 (données annexes)
// reçus et envoyés sur les ports média (E810 en DPDK, AF_XDP ou socket du noyau).
//
// libmtl.so est chargée au lancement (dlopen) : le Core démarre sans elle. Les
// en-têtes de MTL (vendored, include/) donnent les types ; seules les
// fonctions sont prises dans la bibliothèque.
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "st30_pipeline_api.h"
#include "st40_pipeline_api.h"
#include "st_pipeline_api.h"

static void *lib;

#define F(name) static __typeof__(&name) p_##name
F(mtl_init);
F(mtl_uninit);
F(st20p_rx_create);
F(st20p_rx_get_frame);
F(st20p_rx_put_frame);
F(st20p_rx_free);
F(st20p_rx_get_session_stats);
F(st20p_rx_set_block_timeout);
F(st20p_tx_create);
F(st20p_tx_get_frame);
F(st20p_tx_put_frame);
F(st20p_tx_free);
F(st20p_tx_set_block_timeout);
F(st30p_rx_create);
F(st30p_rx_get_frame);
F(st30p_rx_put_frame);
F(st30p_rx_free);
F(st30p_rx_get_session_stats);
F(st30p_rx_set_block_timeout);
F(st30p_tx_create);
F(st30p_tx_get_frame);
F(st30p_tx_put_frame);
F(st30p_tx_free);
F(st30p_tx_set_block_timeout);
F(st30_calculate_framebuff_size);
F(st40p_rx_create);
F(st40p_rx_get_frame);
F(st40p_rx_put_frame);
F(st40p_rx_free);
F(st40p_rx_get_session_stats);
F(st40p_rx_set_block_timeout);
F(st40p_tx_create);
F(st40p_tx_get_frame);
F(st40p_tx_put_frame);
F(st40p_tx_free);
F(st40p_tx_set_block_timeout);
F(st22p_rx_create);
F(st22p_rx_get_frame);
F(st22p_rx_put_frame);
F(st22p_rx_free);
F(st22p_rx_set_block_timeout);
F(st22p_tx_create);
F(st22p_tx_get_frame);
F(st22p_tx_put_frame);
F(st22p_tx_free);
F(st22p_tx_set_block_timeout);
#undef F
// Les données (st40p) sont facultatives : une bibliothèque sans elles garde la
// vidéo et le son.
static int has_st40p;
// Le ST 2110-22 (vidéo compressée) aussi.
static int has_st22p;
// Facultative : les compteurs d'un port (le débit mesuré, surtout en DPDK).
static __typeof__(&mtl_get_port_stats) p_mtl_get_port_stats;
// Facultative : l'heure du PTP intégré de MTL (DPDK).
static __typeof__(&mtl_ptp_read_time) p_mtl_ptp_read_time;
// Facultative : la durée du sommeil de ses fils (sockets du noyau).
static __typeof__(&mtl_sch_set_sleep_us) p_mtl_sch_set_sleep_us;
static __typeof__(&mtl_sch_enable_sleep) p_mtl_sch_enable_sleep;
// Facultatives : les compteurs et le cadencement (ST 2110-21) d'un émetteur vidéo.
static __typeof__(&st20p_tx_get_session_stats) p_st20p_tx_get_session_stats;
static __typeof__(&st20p_tx_get_pacing_params) p_st20p_tx_get_pacing_params;
// Facultative : le fil de MTL qui porte un émetteur vidéo.
static __typeof__(&st20p_tx_get_sch_idx) p_st20p_tx_get_sch_idx;

static void set_err(char *err, int len, const char *msg) {
    if (err && len > 0) {
        snprintf(err, (size_t)len, "%s", msg);
    }
}

#define SYM(name)                                                                \
    do {                                                                         \
        p_##name = (__typeof__(p_##name))dlsym(lib, #name);                      \
        if (!p_##name) {                                                         \
            snprintf(err, (size_t)errlen, "libmtl has no %s (another version?)", \
                     #name);                                                     \
            goto fail;                                                           \
        }                                                                        \
    } while (0)

// Charge libmtl (`path`). 0, ou -1 avec `err`.
int smtl_load(const char *path, char *err, int errlen) {
    if (lib) {
        return 0;
    }
    void *l = dlopen(path, RTLD_NOW | RTLD_GLOBAL);
    if (!l) {
        set_err(err, errlen, dlerror());
        return -1;
    }
    lib = l;
    SYM(mtl_init);
    SYM(mtl_uninit);
    SYM(st20p_rx_create);
    SYM(st20p_rx_get_frame);
    SYM(st20p_rx_put_frame);
    SYM(st20p_rx_free);
    SYM(st20p_rx_get_session_stats);
    SYM(st20p_rx_set_block_timeout);
    SYM(st20p_tx_create);
    SYM(st20p_tx_get_frame);
    SYM(st20p_tx_put_frame);
    SYM(st20p_tx_free);
    SYM(st20p_tx_set_block_timeout);
    SYM(st30p_rx_create);
    SYM(st30p_rx_get_frame);
    SYM(st30p_rx_put_frame);
    SYM(st30p_rx_free);
    SYM(st30p_rx_get_session_stats);
    SYM(st30p_rx_set_block_timeout);
    SYM(st30p_tx_create);
    SYM(st30p_tx_get_frame);
    SYM(st30p_tx_put_frame);
    SYM(st30p_tx_free);
    SYM(st30p_tx_set_block_timeout);
    SYM(st30_calculate_framebuff_size);
    p_mtl_get_port_stats = (__typeof__(p_mtl_get_port_stats))dlsym(lib, "mtl_get_port_stats");
    p_mtl_ptp_read_time = (__typeof__(p_mtl_ptp_read_time))dlsym(lib, "mtl_ptp_read_time");
    p_mtl_sch_set_sleep_us = (__typeof__(p_mtl_sch_set_sleep_us))dlsym(lib, "mtl_sch_set_sleep_us");
    p_mtl_sch_enable_sleep = (__typeof__(p_mtl_sch_enable_sleep))dlsym(lib, "mtl_sch_enable_sleep");
    p_st20p_tx_get_session_stats = (__typeof__(p_st20p_tx_get_session_stats))dlsym(lib, "st20p_tx_get_session_stats");
    p_st20p_tx_get_pacing_params = (__typeof__(p_st20p_tx_get_pacing_params))dlsym(lib, "st20p_tx_get_pacing_params");
    p_st20p_tx_get_sch_idx = (__typeof__(p_st20p_tx_get_sch_idx))dlsym(lib, "st20p_tx_get_sch_idx");
#define OPT(name) p_##name = (__typeof__(p_##name))dlsym(lib, #name)
    OPT(st40p_rx_create);
    OPT(st40p_rx_get_frame);
    OPT(st40p_rx_put_frame);
    OPT(st40p_rx_free);
    OPT(st40p_rx_get_session_stats);
    OPT(st40p_rx_set_block_timeout);
    OPT(st40p_tx_create);
    OPT(st40p_tx_get_frame);
    OPT(st40p_tx_put_frame);
    OPT(st40p_tx_free);
    OPT(st40p_tx_set_block_timeout);
    OPT(st22p_rx_create);
    OPT(st22p_rx_get_frame);
    OPT(st22p_rx_put_frame);
    OPT(st22p_rx_free);
    OPT(st22p_rx_set_block_timeout);
    OPT(st22p_tx_create);
    OPT(st22p_tx_get_frame);
    OPT(st22p_tx_put_frame);
    OPT(st22p_tx_free);
    OPT(st22p_tx_set_block_timeout);
#undef OPT
    has_st22p = p_st22p_rx_create && p_st22p_rx_get_frame && p_st22p_rx_put_frame && p_st22p_rx_free &&
                p_st22p_rx_set_block_timeout && p_st22p_tx_create && p_st22p_tx_get_frame && p_st22p_tx_put_frame &&
                p_st22p_tx_free && p_st22p_tx_set_block_timeout;
    has_st40p = p_st40p_rx_create && p_st40p_rx_get_frame && p_st40p_rx_put_frame && p_st40p_rx_free &&
                p_st40p_rx_get_session_stats && p_st40p_rx_set_block_timeout && p_st40p_tx_create &&
                p_st40p_tx_get_frame && p_st40p_tx_put_frame && p_st40p_tx_free && p_st40p_tx_set_block_timeout;
    return 0;
fail:
    // Une version qui ne convient pas : refermée, et la suivante essayée en entier (aucune
    // fonction de celle-ci ne sera appelée).
    dlclose(l);
    lib = NULL;
    p_mtl_get_port_stats = NULL;
    p_mtl_ptp_read_time = NULL;
    p_mtl_sch_set_sleep_us = NULL;
    p_mtl_sch_enable_sleep = NULL;
    p_st20p_tx_get_session_stats = NULL;
    p_st20p_tx_get_pacing_params = NULL;
    p_st20p_tx_get_sch_idx = NULL;
    return -1;
}

// Un port média : son nom pour MTL (« 0000:3b:00.0 » en DPDK,
// « native_af_xdp:ens2f0 », « kernel:ens2f0 »), son mode, son adresse, et les files
// de la carte à ouvrir (une par patte de flux ; 0 : 16).
typedef struct {
    char name[64];
    int pmd; // enum mtl_pmd_type
    uint8_t ip[4];
    uint8_t mask[4];
    uint8_t gateway[4];
    uint16_t tx_queues;
    uint16_t rx_queues;
} smtl_port;

typedef struct {
    uint32_t width, height;
    int fps; // enum st_fps
    int interlaced;
} smtl_video;

// Une image (une trame en entrelacé) prise à MTL.
typedef struct {
    void *frame;
    uint8_t *data;
    uint64_t linesize;
    uint32_t width, height;
    int second_field;
    int complete;
    uint64_t timestamp;
} smtl_frame;

// L'heure TAI du serveur (tenue par PTP/NTP) : CLOCK_REALTIME + décalage.
static uint64_t tai_offset_ns;
static uint64_t system_tai(void *priv) {
    (void)priv;
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec + tai_offset_ns;
}

// Le PTP intégré de MTL (DPDK, le port PTP est un port média) : chaque mesure du grandmaster
// (réponse Delay_Resp, port primaire) laisse son écart, le décalage UTC annoncé, leur nombre et
// l'heure (CLOCK_MONOTONIC) de la dernière.
static int64_t ptp_delta;
static int32_t ptp_utc;
static uint64_t ptp_syncs;
static uint64_t ptp_last_ns;
static uint64_t mono_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}
static void ptp_notify(void *priv, struct mtl_ptp_sync_notify_meta *meta) {
    (void)priv;
    __atomic_store_n(&ptp_delta, meta->delta, __ATOMIC_RELAXED);
    __atomic_store_n(&ptp_utc, (int32_t)meta->master_utc_offset, __ATOMIC_RELAXED);
    __atomic_store_n(&ptp_last_ns, mono_ns(), __ATOMIC_RELAXED);
    __atomic_add_fetch(&ptp_syncs, 1, __ATOMIC_RELEASE);
}

// Le débit (Mb/s) que chaque fil d'envoi de MTL prend au plus (0 : celui de MTL). Posé avant
// `smtl_open` : par les sockets du noyau, un seul fil ne suit pas plusieurs flux HD.
static uint32_t sch_quota_mbs;
void smtl_set_sch_quota(uint32_t mbs) {
    sch_quota_mbs = mbs;
}

// Mode sûr (DPDK) : cadencement par le processeur (`tsc`) et files d'envoi plafonnées à
// `txq_cap` (0 : pas de plafond). Posé avant `smtl_open` ; STRATA_MTL_PACING et STRATA_MTL_TXQ
// l'emportent.
static int safe_tsc;
static uint16_t safe_txq_cap;
void smtl_set_safe(int tsc, uint16_t txq_cap) {
    safe_tsc = tsc;
    safe_txq_cap = txq_cap;
}

typedef struct {
    mtl_handle mt;
    char ports[MTL_PORT_MAX][MTL_PORT_MAX_LEN];
    int num_ports;
} smtl;

// Ouvre MTL sur `n` ports (1, ou 2 : rouge et bleu en 2022-7). `lcores` :
// les cœurs de ses fils (« 2,3 »), ou NULL. `ptp` : le PTP intégré de MTL (DPDK) tient son heure
// (l'horloge de la carte, en TAI) ; sinon, l'heure du système plus `tai_offset` secondes.
void *smtl_open(const smtl_port *ports, int n, uint32_t tai_offset, int ptp, const char *lcores, char *err, int errlen) {
    if (!lib) {
        set_err(err, errlen, "libmtl is not loaded");
        return NULL;
    }
    if (n < 1 || n > MTL_PORT_MAX) {
        set_err(err, errlen, "1 or 2 media ports");
        return NULL;
    }
    tai_offset_ns = (uint64_t)tai_offset * 1000000000ull;
    static struct mtl_init_params p;
    memset(&p, 0, sizeof(p));
    smtl *s = (smtl *)calloc(1, sizeof(smtl));
    for (int i = 0; i < n; i++) {
        snprintf(p.port[i], sizeof(p.port[i]), "%s", ports[i].name);
        snprintf(s->ports[i], sizeof(s->ports[i]), "%s", ports[i].name);
        p.pmd[i] = (enum mtl_pmd_type)ports[i].pmd;
        memcpy(p.sip_addr[i], ports[i].ip, 4);
        memcpy(p.netmask[i], ports[i].mask, 4);
        memcpy(p.gateway[i], ports[i].gateway, 4);
        // Une file par patte de flux (DPDK, AF_XDP) : MTL les ouvre toutes au départ et ne
        // peut plus en ajouter ensuite ; en DPDK il s'arrête au maximum de la carte.
        p.tx_queues_cnt[i] = ports[i].tx_queues ? ports[i].tx_queues : 16;
        // Plafond des files d'envoi : STRATA_MTL_TXQ=8, sinon celui du mode sûr.
        const char *txq = getenv("STRATA_MTL_TXQ");
        uint16_t cap = (txq && atoi(txq) > 0) ? (uint16_t)atoi(txq) : safe_txq_cap;
        if (cap > 0 && cap < p.tx_queues_cnt[i]) {
            p.tx_queues_cnt[i] = cap;
        }
        p.rx_queues_cnt[i] = ports[i].rx_queues ? ports[i].rx_queues : 16;
    }
    p.num_ports = (uint8_t)n;
    s->num_ports = n;
    p.flags = MTL_FLAG_DEV_AUTO_START_STOP | MTL_FLAG_BIND_NUMA;
    // Sockets du noyau seulement : ses fils dorment quand ils n'ont rien à faire, au lieu de
    // tourner à vide (un cœur pris en permanence). En DPDK (ou AF_XDP), ils tournent : dormir
    // retarde les premiers paquets de chaque image et les envoie par rafales.
    int kernel = 1;
    for (int i = 0; i < n; i++) {
        if (ports[i].pmd != MTL_PMD_KERNEL_SOCKET) {
            kernel = 0;
        }
    }
    if (kernel) {
        p.flags |= MTL_FLAG_TASKLET_SLEEP;
    }
    if (sch_quota_mbs) {
        p.data_quota_mbs_per_sch = sch_quota_mbs;
    }
    p.log_level = MTL_LOG_LEVEL_ERR;
    // Cadencement des envois : STRATA_MTL_PACING=tsc, rl ou auto, sinon celui du mode sûr.
    const char *pacing = getenv("STRATA_MTL_PACING");
    if (pacing && strcmp(pacing, "tsc") == 0) {
        p.pacing = ST21_TX_PACING_WAY_TSC;
    } else if (pacing && strcmp(pacing, "rl") == 0) {
        p.pacing = ST21_TX_PACING_WAY_RL;
    } else if (!(pacing && strcmp(pacing, "auto") == 0) && safe_tsc) {
        p.pacing = ST21_TX_PACING_WAY_TSC;
    }
    if (ptp) {
        // Le PTP de MTL sur le port média, et son heure (celle de la carte) pour les flux. Pas
        // son PHC2SYS : il mettrait l'heure du système en TAI (sans le décalage UTC) ; c'est le
        // Core qui la donne à chrony (mémoire partagée), en UTC.
        p.flags |= MTL_FLAG_PTP_ENABLE;
        p.ptp_get_time_fn = NULL;
        p.ptp_sync_notify = ptp_notify;
        __atomic_store_n(&ptp_syncs, 0, __ATOMIC_RELAXED);
    } else {
        p.ptp_get_time_fn = system_tai;
    }
    p.lcores = (char *)lcores;
    s->mt = p_mtl_init(&p);
    if (!s->mt) {
        set_err(err, errlen,
                "cannot start MTL on the media ports (hugepages, port names and addresses, "
                "rights?)");
        free(s);
        return NULL;
    }
    // De lui-même, un fil d'envoi dort jusqu'à 1 ms, même juste avant une trame : elle partait
    // jusqu'à 0,7 ms en retard, puis en rafale, et un récepteur strict répétait ou sautait une
    // image. Sous 200 µs, MTL dort par très petits pas : chaque trame part à l'heure, pour autant
    // de processeur. STRATA_MTL_SLEEP_US : une autre durée (0 : celle de MTL).
    if (kernel && p_mtl_sch_set_sleep_us) {
        const char *us = getenv("STRATA_MTL_SLEEP_US");
        p_mtl_sch_set_sleep_us(s->mt, us ? (uint64_t)strtoul(us, NULL, 10) : 100);
    }
    return s;
}

// Le fil `mtl_sch_<idx>` dort quand il n'a rien à faire (`on`), ou jamais. 0, ou -1.
int smtl_sch_sleep(void *h, int idx, int on) {
    smtl *s = (smtl *)h;
    return p_mtl_sch_enable_sleep ? p_mtl_sch_enable_sleep(s->mt, idx, on != 0) : -1;
}

// Les compteurs du port `port` (0 ou 1) : octets reçus, envoyés, paquets perdus par la
// carte. 0, ou -1 sans eux.
int smtl_port_stats(void *h, int port, uint64_t *rx_bytes, uint64_t *tx_bytes, uint64_t *rx_dropped) {
    smtl *s = (smtl *)h;
    struct mtl_port_status st;
    if (!s || !p_mtl_get_port_stats) {
        return -1;
    }
    memset(&st, 0, sizeof(st));
    if (p_mtl_get_port_stats(s->mt, (enum mtl_port)port, &st) != 0) {
        return -1;
    }
    *rx_bytes = st.rx_bytes;
    *tx_bytes = st.tx_bytes;
    *rx_dropped = st.rx_hw_dropped_packets;
    return 0;
}

// Le PTP intégré : le nombre de mesures, la dernière (écart en ns, décalage UTC en s) et son âge
// (ns). 0, ou -1 sans aucune mesure.
int smtl_ptp_state(void *h, uint64_t *syncs, int64_t *delta, int32_t *utc, uint64_t *age_ns) {
    (void)h;
    uint64_t n = __atomic_load_n(&ptp_syncs, __ATOMIC_ACQUIRE);
    *syncs = n;
    if (!n) {
        return -1;
    }
    *delta = __atomic_load_n(&ptp_delta, __ATOMIC_RELAXED);
    *utc = __atomic_load_n(&ptp_utc, __ATOMIC_RELAXED);
    uint64_t last = __atomic_load_n(&ptp_last_ns, __ATOMIC_RELAXED);
    uint64_t now = mono_ns();
    *age_ns = now > last ? now - last : 0;
    return 0;
}

// L'heure de MTL (PTP intégré : celle de la carte, en TAI), en ns ; 0 : inconnue.
uint64_t smtl_ptp_time(void *h) {
    smtl *s = (smtl *)h;
    if (!s || !p_mtl_ptp_read_time) {
        return 0;
    }
    return p_mtl_ptp_read_time(s->mt);
}

void smtl_close(void *h) {
    smtl *s = (smtl *)h;
    if (s) {
        p_mtl_uninit(s->mt);
        free(s);
    }
}

// MTL ne sait faire du v210 que pour une largeur multiple de 6 (1920, 3840) : sinon (1280), le
// format du réseau tel quel (RFC 4175, 4:2:2 10 bits gros-boutiste), converti par l'appelant.
static enum st_frame_fmt frame_fmt(smtl_video v) {
    return v.width % 6 == 0 ? ST_FRAME_FMT_V210 : ST_FRAME_FMT_YUV422RFC4175PG2BE10;
}

// Reçoit un flux vidéo : `n` pattes (rouge, et bleue en 2022-7) ;
// `port_index[i]` : le port média de chaque patte.
void *smtl_rx_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                   const uint16_t *udp, const uint8_t (*sip)[4], uint8_t pt, smtl_video v, char *err, int errlen) {
    smtl *s = (smtl *)h;
    struct st20p_rx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.ip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
        // Une source précise (multicast SSM, IGMPv3) : les autres sont ignorées.
        if (sip && (sip[i][0] | sip[i][1] | sip[i][2] | sip[i][3])) {
            memcpy(ops.port.mcast_sip_addr[i], sip[i], 4);
        }
    }
    ops.port.payload_type = pt;
    ops.width = v.width;
    ops.height = v.height;
    ops.fps = (enum st_fps)v.fps;
    ops.interlaced = v.interlaced != 0;
    ops.transport_fmt = ST20_FMT_YUV_422_10BIT;
    ops.output_fmt = frame_fmt(v);
    ops.device = ST_PLUGIN_DEVICE_AUTO;
    // De la marge : le fil qui lit peut prendre du retard un instant (le processeur pris par un
    // encodage) sans que MTL jette d'images ; lues dès qu'elles sont là, elles n'attendent pas plus.
    ops.framebuff_cnt = 8;
    ops.flags = ST20P_RX_FLAG_BLOCK_GET;
    st20p_rx_handle rx = p_st20p_rx_create(s->mt, &ops);
    if (!rx) {
        set_err(err, errlen, "cannot receive this ST 2110 flow (address, format?)");
        return NULL;
    }
    p_st20p_rx_set_block_timeout(rx, 200ull * 1000000ull);
    return rx;
}

// La prochaine image reçue (attend 200 ms au plus) : 1, ou 0.
int smtl_rx_get(void *rx, smtl_frame *out) {
    struct st_frame *f = p_st20p_rx_get_frame((st20p_rx_handle)rx);
    if (!f) {
        return 0;
    }
    out->frame = f;
    out->data = (uint8_t *)f->addr[0];
    out->linesize = f->linesize[0];
    out->width = f->width;
    // Les lignes du tampon : une trame (la moitié) en entrelacé.
    out->height = f->interlaced ? f->height / 2 : f->height;
    out->second_field = f->second_field;
    out->complete = f->status == ST_FRAME_STATUS_COMPLETE || f->status == ST_FRAME_STATUS_RECONSTRUCTED;
    out->timestamp = f->timestamp;
    return 1;
}

void smtl_rx_put(void *rx, void *frame) {
    p_st20p_rx_put_frame((st20p_rx_handle)rx, (struct st_frame *)frame);
}

// Reçus, perdus (avant 2022-7), perdus pour de bon (après 2022-7), par patte : reçus, perdus ;
// puis les octets de chaque patte, les rejetés (SSRC, type de charge), les doublons 2022-7.
void smtl_rx_stats(void *rx, uint64_t *out) {
    struct st20_rx_user_stats st;
    memset(&st, 0, sizeof(st));
    if (p_st20p_rx_get_session_stats((st20p_rx_handle)rx, &st) == 0) {
        out[0] = st.common.stat_pkts_received;
        out[1] = st.common.stat_lost_packets;
        out[2] = st.common.stat_pkts_unrecovered;
        for (int i = 0; i < 2 && i < MTL_SESSION_PORT_MAX; i++) {
            out[3 + 2 * i] = st.common.port[i].packets;
            out[4 + 2 * i] = st.common.port[i].lost_packets;
            out[7 + i] = st.common.port[i].bytes;
        }
        out[9] = st.common.stat_pkts_wrong_ssrc_dropped;
        out[10] = st.common.stat_pkts_wrong_pt_dropped;
        out[11] = st.common.stat_pkts_redundant;
        // Les images : reçues, jetées faute de place (lecture trop lente), incomplètes sur le fil,
        // complétées par l'autre patte ; les paquets écartés (taille, trame, place, anneau).
        out[12] = st.common.stat_frames_received;
        out[13] = st.common.stat_frames_dropped;
        out[14] = st.stat_frames_incomplete;
        out[15] = st.frames_partial[0];
        out[16] = MTL_SESSION_PORT_MAX > 1 ? st.frames_partial[1] : 0;
        out[17] = st.stat_pkts_wrong_len_dropped;
        out[18] = st.stat_pkts_wrong_interlace_dropped;
        out[19] = st.stat_pkts_no_slot;
        out[20] = st.stat_pkts_rtp_ring_full;
        out[21] = st.stat_pkts_idx_dropped + st.stat_pkts_offset_dropped;
    }
}

void smtl_rx_close(void *rx) {
    p_st20p_rx_free((st20p_rx_handle)rx);
}

// La détection du format d'un flux vidéo non compressé : MTL le lit dans les paquets (lignes par
// image, écart des horodatages, trames). Une session à part, fermée dès le format connu : la
// réception s'ouvre ensuite à ce format, comme pour un format réglé.
typedef struct {
    st20p_rx_handle rx;
    int found;
    smtl_video v;
} smtl_detect;

// Appelé par MTL depuis un de ses fils, une fois le format trouvé.
static int on_detected(void *priv, const struct st20_detect_meta *meta, struct st20_detect_reply *reply) {
    (void)reply;
    smtl_detect *d = (smtl_detect *)priv;
    d->v.width = (uint32_t)meta->width;
    d->v.height = (uint32_t)meta->height;
    d->v.fps = (int)meta->fps;
    d->v.interlaced = meta->interlaced ? 1 : 0;
    __atomic_store_n(&d->found, 1, __ATOMIC_RELEASE);
    return 0;
}

void *smtl_detect_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                       const uint16_t *udp, const uint8_t (*sip)[4], uint8_t pt, char *err, int errlen) {
    smtl *s = (smtl *)h;
    smtl_detect *d = calloc(1, sizeof(*d));
    if (!d) {
        set_err(err, errlen, "out of memory");
        return NULL;
    }
    struct st20p_rx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.priv = d;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.ip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
        if (sip && (sip[i][0] | sip[i][1] | sip[i][2] | sip[i][3])) {
            memcpy(ops.port.mcast_sip_addr[i], sip[i], 4);
        }
    }
    ops.port.payload_type = pt;
    // Remplacés par ce que MTL trouve.
    ops.width = 1920;
    ops.height = 1080;
    ops.fps = ST_FPS_P50;
    ops.transport_fmt = ST20_FMT_YUV_422_10BIT;
    // Le format du réseau tel quel : rien à convertir, aucune image n'est lue ici.
    ops.output_fmt = ST_FRAME_FMT_YUV422RFC4175PG2BE10;
    ops.device = ST_PLUGIN_DEVICE_AUTO;
    ops.framebuff_cnt = 2;
    ops.flags = ST20P_RX_FLAG_AUTO_DETECT;
    ops.notify_detected = on_detected;
    d->rx = p_st20p_rx_create(s->mt, &ops);
    if (!d->rx) {
        free(d);
        set_err(err, errlen, "cannot receive this ST 2110 flow (address?)");
        return NULL;
    }
    return d;
}

// Le format trouvé : 1 (et `out` rempli), ou 0 tant qu'il ne l'est pas.
int smtl_detect_poll(void *det, smtl_video *out) {
    smtl_detect *d = (smtl_detect *)det;
    if (!__atomic_load_n(&d->found, __ATOMIC_ACQUIRE)) {
        return 0;
    }
    *out = d->v;
    return 1;
}

void smtl_rx_stats(void *rx, uint64_t *out);
// Les compteurs de la session de détection (les mêmes que ceux d'une réception).
void smtl_detect_stats(void *det, uint64_t *out) {
    smtl_rx_stats(((smtl_detect *)det)->rx, out);
}

void smtl_detect_close(void *det) {
    smtl_detect *d = (smtl_detect *)det;
    // MTL n'appelle plus `on_detected` une fois la session libérée.
    p_st20p_rx_free(d->rx);
    free(d);
}

// Envoie un flux vidéo : `n` pattes, vers `ip` / `udp`.
// `pacing` : 0 N (étroit, par défaut), 1 W (large), 2 NL (étroit linéaire) — ST 2110-21.
// `ssrc` (0 : au hasard) ; `user_time` : l'appelant donne l'instant TAI de chaque image (IPMX :
// ses rapports RTCP partent avant elle, avec le même horodatage).
void *smtl_tx_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                   const uint16_t *udp, uint8_t pt, smtl_video v, int pacing, uint32_t ssrc, int user_time, char *err,
                   int errlen) {
    smtl *s = (smtl *)h;
    struct st20p_tx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.dip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
    }
    ops.port.payload_type = pt;
    ops.port.ssrc = ssrc;
    ops.width = v.width;
    ops.height = v.height;
    ops.fps = (enum st_fps)v.fps;
    ops.interlaced = v.interlaced != 0;
    ops.input_fmt = frame_fmt(v);
    ops.transport_fmt = ST20_FMT_YUV_422_10BIT;
    ops.transport_pacing = pacing == 1 ? ST21_PACING_WIDE : pacing == 2 ? ST21_PACING_LINEAR : ST21_PACING_NARROW;
    ops.transport_packing = ST20_PACKING_BPM;
    ops.device = ST_PLUGIN_DEVICE_AUTO;
    // Les images sont remises deux à trois périodes avant leur époque (gardées par MTL jusque-là) :
    // de quoi en tenir trois en attente, une en cours d'envoi et une en cours de remplissage.
    ops.framebuff_cnt = 6;
    ops.flags = ST20P_TX_FLAG_BLOCK_GET;
    if (user_time) {
        // Chaque image sur l'époque de son instant (ST 2110-21), son horodatage RTP celui-là ;
        // une image arrivée trop tard (plus d'une image) est jetée, pas envoyée d'un bloc.
        ops.flags |= ST20P_TX_FLAG_USER_TIMESTAMP | ST20P_TX_FLAG_USER_PACING | ST20P_TX_FLAG_DROP_WHEN_LATE;
    }
    st20p_tx_handle tx = p_st20p_tx_create(s->mt, &ops);
    if (!tx) {
        set_err(err, errlen, "cannot send this ST 2110 flow (address, format?)");
        return NULL;
    }
    p_st20p_tx_set_block_timeout(tx, 200ull * 1000000ull);
    return tx;
}

// Une image libre à remplir (attend 200 ms au plus) : 1, ou 0.
int smtl_tx_get(void *tx, smtl_frame *out) {
    struct st_frame *f = p_st20p_tx_get_frame((st20p_tx_handle)tx);
    if (!f) {
        return 0;
    }
    out->frame = f;
    out->data = (uint8_t *)f->addr[0];
    out->linesize = f->linesize[0];
    out->width = f->width;
    // Les lignes du tampon : une trame (la moitié) en entrelacé.
    out->height = f->interlaced ? f->height / 2 : f->height;
    out->second_field = f->second_field;
    out->complete = 1;
    out->timestamp = 0;
    return 1;
}

// Envoie l'image remplie ; en entrelacé, `second_field` dit quelle trame.
// `tai_ns` : l'instant d'envoi (TAI), ou 0 (le rythme de MTL).
int smtl_tx_put(void *tx, void *frame, int second_field, uint64_t tai_ns) {
    struct st_frame *f = (struct st_frame *)frame;
    f->second_field = second_field != 0;
    if (tai_ns) {
        f->tfmt = ST10_TIMESTAMP_FMT_TAI;
        f->timestamp = tai_ns;
    }
    return p_st20p_tx_put_frame((st20p_tx_handle)tx, f);
}

void smtl_tx_close(void *tx) {
    p_st20p_tx_free((st20p_tx_handle)tx);
}

// Le numéro du fil de MTL qui porte cet émetteur, ou -1 (inconnu).
int smtl_tx_sch(void *tx) {
    return p_st20p_tx_get_sch_idx ? p_st20p_tx_get_sch_idx((st20p_tx_handle)tx) : -1;
}

// Les compteurs d'un émetteur vidéo (`out` : 10 valeurs) et son cadencement : 0, ou -1 sans
// eux (une MTL plus ancienne). out : images parties, jetées (en retard), époques sautées,
// époques en avance, horodatages refusés, époques décalées, TRoffset manqué, trames du haut,
// du bas, images trop longues. `pacing` : TRoffset (ns), TRS (ns), VRX (paquets).
int smtl_tx_stats(void *tx, uint64_t *out, double *pacing) {
    if (!p_st20p_tx_get_session_stats) {
        return -1;
    }
    // La structure de cette MTL peut avoir grandi : de la place en plus.
    union {
        struct st20_tx_user_stats s;
        uint8_t room[4096];
    } u;
    memset(&u, 0, sizeof(u));
    if (p_st20p_tx_get_session_stats((st20p_tx_handle)tx, &u.s) < 0) {
        return -1;
    }
    out[0] = u.s.common.stat_frames_sent;
    out[1] = u.s.common.stat_frames_dropped;
    out[2] = u.s.common.stat_epoch_drop;
    out[3] = u.s.common.stat_epoch_onward;
    out[4] = u.s.common.stat_error_user_timestamp;
    out[5] = u.s.common.stat_epoch_mismatch;
    out[6] = u.s.stat_epoch_troffset_mismatch;
    out[7] = u.s.stat_interlace_first_field;
    out[8] = u.s.stat_interlace_second_field;
    out[9] = u.s.common.stat_exceed_frame_time;
    pacing[0] = pacing[1] = pacing[2] = 0;
    if (p_st20p_tx_get_pacing_params) {
        uint32_t vrx = 0;
        if (p_st20p_tx_get_pacing_params((st20p_tx_handle)tx, &pacing[0], &pacing[1], &vrx) == 0) {
            pacing[2] = vrx;
        }
    }
    return 0;
}

// ---------- Le son : ST 2110-30 ----------

// Un flux audio : canaux, format (enum st30_fmt : 1 L16, 2 L24), durée des
// paquets (enum st30_ptime : 0 pour 1 ms), 48 kHz ; `frame_ms` : la durée d'un
// bloc échangé avec le Core.
typedef struct {
    uint16_t channels;
    int fmt;
    int ptime;
    uint32_t frame_ms;
} smtl_audio;

// Un bloc de son : les échantillons tels que sur le réseau (gros-boutiens,
// entrelacés).
typedef struct {
    void *frame;
    uint8_t *data;
    uint64_t size;
    uint64_t timestamp;
    int complete;
} smtl_aframe;

static int audio_frame_size(smtl_audio a) {
    return p_st30_calculate_framebuff_size((enum st30_fmt)a.fmt, (enum st30_ptime)a.ptime, ST30_SAMPLING_48K,
                                           a.channels, (uint64_t)a.frame_ms * 1000000ull, NULL);
}

// Reçoit un flux audio : `n` pattes (2022-7 comme la vidéo).
void *smtl_arx_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                    const uint16_t *udp, const uint8_t (*sip)[4], uint8_t pt, smtl_audio a, char *err, int errlen) {
    smtl *s = (smtl *)h;
    int size = audio_frame_size(a);
    if (size <= 0) {
        set_err(err, errlen, "unsupported audio format (channels, sample size, packet time)");
        return NULL;
    }
    struct st30p_rx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.ip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
        // Une source précise (multicast SSM, IGMPv3) : les autres sont ignorées.
        if (sip && (sip[i][0] | sip[i][1] | sip[i][2] | sip[i][3])) {
            memcpy(ops.port.mcast_sip_addr[i], sip[i], 4);
        }
    }
    ops.port.payload_type = pt;
    ops.fmt = (enum st30_fmt)a.fmt;
    ops.channel = a.channels;
    ops.sampling = ST30_SAMPLING_48K;
    ops.ptime = (enum st30_ptime)a.ptime;
    ops.framebuff_cnt = 4;
    ops.framebuff_size = (uint32_t)size;
    ops.flags = ST30P_RX_FLAG_BLOCK_GET;
    st30p_rx_handle rx = p_st30p_rx_create(s->mt, &ops);
    if (!rx) {
        set_err(err, errlen, "cannot receive this ST 2110-30 flow (address, format?)");
        return NULL;
    }
    p_st30p_rx_set_block_timeout(rx, 200ull * 1000000ull);
    return rx;
}

// Le prochain bloc reçu (attend 200 ms au plus) : 1, ou 0.
int smtl_arx_get(void *rx, smtl_aframe *out) {
    struct st30_frame *f = p_st30p_rx_get_frame((st30p_rx_handle)rx);
    if (!f) {
        return 0;
    }
    out->frame = f;
    out->data = (uint8_t *)f->addr;
    out->size = f->data_size ? f->data_size : f->buffer_size;
    out->timestamp = f->timestamp;
    out->complete = 1;
    return 1;
}

void smtl_arx_put(void *rx, void *frame) {
    p_st30p_rx_put_frame((st30p_rx_handle)rx, (struct st30_frame *)frame);
}

// Reçus, perdus (avant 2022-7), perdus pour de bon (après 2022-7), par patte : reçus, perdus ;
// puis les octets de chaque patte, les rejetés (SSRC, type de charge), les doublons 2022-7.
void smtl_arx_stats(void *rx, uint64_t *out) {
    struct st30_rx_user_stats st;
    memset(&st, 0, sizeof(st));
    if (p_st30p_rx_get_session_stats((st30p_rx_handle)rx, &st) == 0) {
        out[0] = st.common.stat_pkts_received;
        out[1] = st.common.stat_lost_packets;
        out[2] = st.common.stat_pkts_unrecovered;
        for (int i = 0; i < 2 && i < MTL_SESSION_PORT_MAX; i++) {
            out[3 + 2 * i] = st.common.port[i].packets;
            out[4 + 2 * i] = st.common.port[i].lost_packets;
            out[7 + i] = st.common.port[i].bytes;
        }
        out[9] = st.common.stat_pkts_wrong_ssrc_dropped;
        out[10] = st.common.stat_pkts_wrong_pt_dropped;
        out[11] = st.common.stat_pkts_redundant;
    }
}

void smtl_arx_close(void *rx) {
    p_st30p_rx_free((st30p_rx_handle)rx);
}

// Envoie un flux audio : `n` pattes, vers `ip` / `udp`.
void *smtl_atx_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                    const uint16_t *udp, const uint8_t (*sip)[4], uint8_t pt, smtl_audio a, uint32_t ssrc, int user_time,
                    char *err, int errlen) {
    (void)sip;
    smtl *s = (smtl *)h;
    int size = audio_frame_size(a);
    if (size <= 0) {
        set_err(err, errlen, "unsupported audio format (channels, sample size, packet time)");
        return NULL;
    }
    struct st30p_tx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.dip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
    }
    ops.port.payload_type = pt;
    ops.fmt = (enum st30_fmt)a.fmt;
    ops.channel = a.channels;
    ops.sampling = ST30_SAMPLING_48K;
    ops.ptime = (enum st30_ptime)a.ptime;
    // Remis deux blocs avant leur instant : de quoi en tenir deux en attente, un en cours d'envoi
    // et un en cours de remplissage, avec du jeu.
    ops.framebuff_cnt = 6;
    ops.framebuff_size = (uint32_t)size;
    ops.port.ssrc = ssrc;
    ops.flags = ST30P_TX_FLAG_BLOCK_GET;
    if (user_time) {
        ops.flags |= ST30P_TX_FLAG_USER_PACING | ST30P_TX_FLAG_DROP_WHEN_LATE;
    }
    st30p_tx_handle tx = p_st30p_tx_create(s->mt, &ops);
    if (!tx) {
        set_err(err, errlen, "cannot send this ST 2110-30 flow (address, format?)");
        return NULL;
    }
    p_st30p_tx_set_block_timeout(tx, 200ull * 1000000ull);
    return tx;
}

// Un bloc libre à remplir (attend 200 ms au plus) : 1, ou 0.
int smtl_atx_get(void *tx, smtl_aframe *out) {
    struct st30_frame *f = p_st30p_tx_get_frame((st30p_tx_handle)tx);
    if (!f) {
        return 0;
    }
    out->frame = f;
    out->data = (uint8_t *)f->addr;
    out->size = f->buffer_size;
    out->timestamp = 0;
    out->complete = 1;
    return 1;
}

int smtl_atx_put(void *tx, void *frame, uint64_t tai_ns) {
    struct st30_frame *f = (struct st30_frame *)frame;
    if (tai_ns) {
        f->tfmt = ST10_TIMESTAMP_FMT_TAI;
        f->timestamp = tai_ns;
    }
    return p_st30p_tx_put_frame((st30p_tx_handle)tx, f);
}

void smtl_atx_close(void *tx) {
    p_st30p_tx_free((st30p_tx_handle)tx);
}

// ---------- Données annexes : ST 2110-40 ----------

// Un paquet ANC (mots sur 8 bits : MTL calcule parité et somme de contrôle).
typedef struct {
    uint16_t c, line, offset, s, stream, did, sdid, size;
    uint8_t udw[255];
} smtl_anc;

#define UDW_MAX (ST40_MAX_META * 255)

static int data_open_check(char *err, int errlen) {
    if (!has_st40p) {
        set_err(err, errlen, "this MTL has no ST 2110-40 (st40p)");
        return -1;
    }
    return 0;
}

// Reçoit un flux de données (le format, entrelacé ou non, se lit dans les paquets).
void *smtl_drx_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                    const uint16_t *udp, const uint8_t (*sip)[4], uint8_t pt, int interlaced, char *err, int errlen) {
    smtl *s = (smtl *)h;
    if (data_open_check(err, errlen)) {
        return NULL;
    }
    struct st40p_rx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.ip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
        // Une source précise (multicast SSM, IGMPv3) : les autres sont ignorées.
        if (sip && (sip[i][0] | sip[i][1] | sip[i][2] | sip[i][3])) {
            memcpy(ops.port.mcast_sip_addr[i], sip[i], 4);
        }
    }
    ops.port.payload_type = pt;
    ops.interlaced = interlaced != 0;
    ops.framebuff_cnt = 4;
    ops.max_udw_buff_size = UDW_MAX;
    ops.flags = ST40P_RX_FLAG_BLOCK_GET;
    st40p_rx_handle rx = p_st40p_rx_create(s->mt, &ops);
    if (!rx) {
        set_err(err, errlen, "cannot receive this ST 2110-40 flow (address?)");
        return NULL;
    }
    p_st40p_rx_set_block_timeout(rx, 200ull * 1000000ull);
    return rx;
}

// Les paquets du prochain bloc reçu (attend 200 ms au plus), copiés dans `out`
// (`max` au plus) : leur nombre, ou -1 sans bloc. `field` : 0 progressif, 2 ou 3.
int smtl_drx_get(void *rx, smtl_anc *out, int max, int *field) {
    struct st40_frame_info *f = p_st40p_rx_get_frame((st40p_rx_handle)rx);
    if (!f) {
        return -1;
    }
    int n = 0;
    for (uint32_t i = 0; i < f->meta_num && n < max; i++) {
        struct st40_meta *m = &f->meta[i];
        smtl_anc *a = &out[n];
        a->c = m->c;
        a->line = m->line_number;
        a->offset = m->hori_offset;
        a->s = m->s;
        a->stream = m->stream_num;
        a->did = m->did & 0xFF;
        a->sdid = m->sdid & 0xFF;
        uint32_t size = m->udw_size > 255 ? 255 : m->udw_size;
        if ((uint64_t)m->udw_offset + size > f->udw_buffer_fill) {
            continue;
        }
        a->size = (uint16_t)size;
        memcpy(a->udw, f->udw_buff_addr + m->udw_offset, size);
        n++;
    }
    *field = f->interlaced ? (f->second_field ? 3 : 2) : 0;
    p_st40p_rx_put_frame((st40p_rx_handle)rx, f);
    return n;
}

// Reçus, perdus (avant 2022-7), perdus pour de bon (après 2022-7), par patte : reçus, perdus ;
// puis les octets de chaque patte, les rejetés (SSRC, type de charge), les doublons 2022-7.
void smtl_drx_stats(void *rx, uint64_t *out) {
    struct st40_rx_user_stats st;
    memset(&st, 0, sizeof(st));
    if (p_st40p_rx_get_session_stats((st40p_rx_handle)rx, &st) == 0) {
        out[0] = st.common.stat_pkts_received;
        out[1] = st.common.stat_lost_packets;
        out[2] = st.common.stat_pkts_unrecovered;
        for (int i = 0; i < 2 && i < MTL_SESSION_PORT_MAX; i++) {
            out[3 + 2 * i] = st.common.port[i].packets;
            out[4 + 2 * i] = st.common.port[i].lost_packets;
            out[7 + i] = st.common.port[i].bytes;
        }
        out[9] = st.common.stat_pkts_wrong_ssrc_dropped;
        out[10] = st.common.stat_pkts_wrong_pt_dropped;
        out[11] = st.common.stat_pkts_redundant;
    }
}

void smtl_drx_close(void *rx) {
    p_st40p_rx_free((st40p_rx_handle)rx);
}

// Envoie un flux de données, `fps` (enum st_fps) celle des trames en entrelacé :
// un bloc par période, à l'instant donné avec lui (voir `smtl_dtx_send`).
void *smtl_dtx_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                    const uint16_t *udp, uint8_t pt, int fps, int interlaced, char *err, int errlen) {
    smtl *s = (smtl *)h;
    if (data_open_check(err, errlen)) {
        return NULL;
    }
    struct st40p_tx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.dip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
    }
    ops.port.payload_type = pt;
    ops.fps = (enum st_fps)fps;
    ops.interlaced = interlaced != 0;
    // Remis deux périodes et demie avant leur instant, comme le son.
    ops.framebuff_cnt = 6;
    ops.max_udw_buff_size = UDW_MAX;
    // Jamais jeté en retard : MTL alterne les trames bloc après bloc, un bloc en moins les
    // inverserait.
    ops.flags = ST40P_TX_FLAG_BLOCK_GET | ST40P_TX_FLAG_USER_PACING | ST40P_TX_FLAG_USER_TIMESTAMP;
    st40p_tx_handle tx = p_st40p_tx_create(s->mt, &ops);
    if (!tx) {
        set_err(err, errlen, "cannot send this ST 2110-40 flow (address?)");
        return NULL;
    }
    p_st40p_tx_set_block_timeout(tx, 200ull * 1000000ull);
    return tx;
}

// Attend un bloc libre (200 ms au plus) et l'envoie avec ces `n` paquets
// (ST40_MAX_META au plus), à l'instant TAI `tai_ns` (0 : le rythme de MTL) : 0, ou -1.
int smtl_dtx_send(void *tx, const smtl_anc *in, int n, uint64_t tai_ns) {
    struct st40_frame_info *f = p_st40p_tx_get_frame((st40p_tx_handle)tx);
    if (!f) {
        return -1;
    }
    uint32_t fill = 0;
    uint32_t k = 0;
    for (int i = 0; i < n && k < ST40_MAX_META; i++) {
        const smtl_anc *a = &in[i];
        if (fill + a->size > f->udw_buffer_size) {
            break;
        }
        struct st40_meta *m = &f->meta[k++];
        m->c = a->c;
        m->line_number = a->line;
        m->hori_offset = a->offset;
        m->s = a->s;
        m->stream_num = a->stream;
        m->did = a->did;
        m->sdid = a->sdid;
        m->udw_size = a->size;
        m->udw_offset = (uint16_t)fill;
        memcpy(f->udw_buff_addr + fill, a->udw, a->size);
        fill += a->size;
    }
    f->meta_num = k;
    f->udw_buffer_fill = fill;
    // Le tampon garde l'instant de son bloc d'avant : toujours reposé.
    f->tfmt = ST10_TIMESTAMP_FMT_TAI;
    f->timestamp = tai_ns;
    return p_st40p_tx_put_frame((st40p_tx_handle)tx, f);
}

void smtl_dtx_close(void *tx) {
    p_st40p_tx_free((st40p_tx_handle)tx);
}

// ---------- La vidéo compressée : ST 2110-22 (JPEG XS) ----------

// Une image en trois plans (Y, Cb, Cr : 4:2:2, 10 bits dans 16, petit-boutiste), celle que le
// greffon JPEG XS prend et rend.
typedef struct {
    void *frame;
    uint8_t *data[3];
    uint64_t linesize[3];
    uint32_t width, height;
    int second_field;
    int complete;
    uint64_t timestamp;
} smtl_frame3;

int smtl_has_st22p(void) {
    return has_st22p;
}

static void frame3_of(struct st_frame *f, smtl_frame3 *out) {
    out->frame = f;
    for (int i = 0; i < 3; i++) {
        out->data[i] = (uint8_t *)f->addr[i];
        out->linesize[i] = f->linesize[i];
    }
    out->width = f->width;
    out->height = f->interlaced ? f->height / 2 : f->height;
    out->second_field = f->second_field;
    out->timestamp = f->timestamp;
}

// Reçoit un flux JPEG XS : décodé par le greffon en 4:2:2 10 bits planaire.
void *smtl22_rx_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                     const uint16_t *udp, const uint8_t (*sip)[4], uint8_t pt, smtl_video v, char *err, int errlen) {
    if (!has_st22p) {
        set_err(err, errlen, "this MTL has no ST 2110-22");
        return NULL;
    }
    smtl *s = (smtl *)h;
    struct st22p_rx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.ip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
        if (sip && (sip[i][0] | sip[i][1] | sip[i][2] | sip[i][3])) {
            memcpy(ops.port.mcast_sip_addr[i], sip[i], 4);
        }
    }
    ops.port.payload_type = pt;
    ops.width = v.width;
    ops.height = v.height;
    ops.fps = (enum st_fps)v.fps;
    ops.interlaced = v.interlaced != 0;
    ops.output_fmt = ST_FRAME_FMT_YUV422PLANAR10LE;
    ops.pack_type = ST22_PACK_CODESTREAM;
    ops.codec = ST22_CODEC_JPEGXS;
    ops.device = ST_PLUGIN_DEVICE_AUTO;
    ops.framebuff_cnt = 6;
    ops.flags = ST22P_RX_FLAG_BLOCK_GET;
    st22p_rx_handle rx = p_st22p_rx_create(s->mt, &ops);
    if (!rx) {
        set_err(err, errlen, "cannot receive this JPEG XS flow (plugin, address, format?)");
        return NULL;
    }
    p_st22p_rx_set_block_timeout(rx, 200ull * 1000000ull);
    return rx;
}

int smtl22_rx_get(void *rx, smtl_frame3 *out) {
    struct st_frame *f = p_st22p_rx_get_frame((st22p_rx_handle)rx);
    if (!f) {
        return 0;
    }
    frame3_of(f, out);
    out->complete = f->status == ST_FRAME_STATUS_COMPLETE || f->status == ST_FRAME_STATUS_RECONSTRUCTED;
    return 1;
}

void smtl22_rx_put(void *rx, void *frame) {
    p_st22p_rx_put_frame((st22p_rx_handle)rx, (struct st_frame *)frame);
}

void smtl22_rx_close(void *rx) {
    p_st22p_rx_free((st22p_rx_handle)rx);
}

// Envoie un flux JPEG XS : `codestream_size` octets par image (par trame en entrelacé), le
// débit voulu.
void *smtl22_tx_open(void *h, const char *name, int n, const int *port_index, const uint8_t (*ip)[4],
                     const uint16_t *udp, uint8_t pt, smtl_video v, uint64_t codestream_size, uint32_t ssrc, int user_time,
                     char *err, int errlen) {
    if (!has_st22p) {
        set_err(err, errlen, "this MTL has no ST 2110-22");
        return NULL;
    }
    smtl *s = (smtl *)h;
    struct st22p_tx_ops ops;
    memset(&ops, 0, sizeof(ops));
    ops.name = name;
    ops.port.num_port = (uint8_t)n;
    for (int i = 0; i < n; i++) {
        snprintf(ops.port.port[i], sizeof(ops.port.port[i]), "%s", s->ports[port_index[i]]);
        memcpy(ops.port.dip_addr[i], ip[i], 4);
        ops.port.udp_port[i] = udp[i];
    }
    ops.port.payload_type = pt;
    ops.width = v.width;
    ops.height = v.height;
    ops.fps = (enum st_fps)v.fps;
    ops.interlaced = v.interlaced != 0;
    ops.input_fmt = ST_FRAME_FMT_YUV422PLANAR10LE;
    ops.pack_type = ST22_PACK_CODESTREAM;
    ops.codec = ST22_CODEC_JPEGXS;
    ops.device = ST_PLUGIN_DEVICE_AUTO;
    ops.quality = ST22_QUALITY_MODE_QUALITY;
    ops.codestream_size = (size_t)codestream_size;
    ops.port.ssrc = ssrc;
    // Remises deux à trois périodes avant leur époque (voir l'envoi ST 2110-20).
    ops.framebuff_cnt = 5;
    ops.flags = ST22P_TX_FLAG_BLOCK_GET;
    if (user_time) {
        ops.flags |= ST22P_TX_FLAG_USER_TIMESTAMP | ST22P_TX_FLAG_USER_PACING;
    }
    st22p_tx_handle tx = p_st22p_tx_create(s->mt, &ops);
    if (!tx) {
        set_err(err, errlen, "cannot send this JPEG XS flow (plugin, address, format?)");
        return NULL;
    }
    p_st22p_tx_set_block_timeout(tx, 200ull * 1000000ull);
    return tx;
}

int smtl22_tx_get(void *tx, smtl_frame3 *out) {
    struct st_frame *f = p_st22p_tx_get_frame((st22p_tx_handle)tx);
    if (!f) {
        return 0;
    }
    frame3_of(f, out);
    out->complete = 1;
    return 1;
}

int smtl22_tx_put(void *tx, void *frame, int second_field, uint64_t tai_ns) {
    struct st_frame *f = (struct st_frame *)frame;
    f->second_field = second_field != 0;
    if (tai_ns) {
        f->tfmt = ST10_TIMESTAMP_FMT_TAI;
        f->timestamp = tai_ns;
    }
    return p_st22p_tx_put_frame((st22p_tx_handle)tx, f);
}

void smtl22_tx_close(void *tx) {
    p_st22p_tx_free((st22p_tx_handle)tx);
}
