// The engine behind the Mac app. See crates/engine/src/lib.rs.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct LbJob LbJob;
typedef struct LbStop LbStop;

typedef struct {
    double speed;       // mm/s
    double power;       // percent
    double khz;
    double pitch;       // mm between lines
    double turn;        // degrees between passes
    uint16_t ns;
    uint16_t passes;
    bool dots;          // greys become dots; otherwise all or nothing
    bool mark_dark;     // engrave the dark parts instead of the light ones
    uint8_t card[3];    // preview color of the card
} LbSetup;

// A box in mm from the top left of the card.
typedef struct {
    double x, y, w, h;
    bool gap;           // a gap that may close up, not a line that may break
} LbSpot;

typedef struct {
    LbSetup setup;
    LbSpot area;
    char name[4];       // such as "C3"
} LbCell;

typedef struct {
    uint16_t ns;
    double full_khz;    // lowest rate that gives full power
    double max_khz;
} LbPulse;

typedef struct {
    double seconds;                 // estimate
    double page_w, page_h;          // the artwork's own size, mm
    double width, height;           // the card as planned, mm
    double fitted_w, fitted_h;      // the artwork on the card, mm
    size_t lines;
    const uint8_t *png;             // preview, owned by the job
    size_t png_len;
    const LbSpot *spots;            // detail too fine to engrave cleanly, owned by the job
    size_t spot_count;
    double edge;                    // from the outermost mark to the edge, mm
    bool linked;                    // a picture in it is linked, not embedded, so it is missing
} LbInfo;

// Functions that can fail return NULL or false and set *error, to free with lb_free_text.
void lb_free_text(char *text);

// Plan artwork on a 53.34 x 83.82 mm card, turned to suit it. Never touches the laser.
LbJob *lb_plan(const uint8_t *svg, size_t len, const LbSetup *setup, char **error);
// The card of test squares, and square i of it. lb_test_cell and lb_pulse are false past the last.
LbJob *lb_test_card(const uint8_t card[3], char **error);
bool lb_test_cell(size_t i, LbCell *out);
bool lb_pulse(size_t i, LbPulse *out);
LbInfo lb_info(const LbJob *job);
void lb_free_job(LbJob *job);

LbStop *lb_stop_new(void);
void lb_stop(LbStop *stop);         // from any thread
void lb_stop_free(LbStop *stop);

// True if one laser is plugged in. Sends nothing to it.
bool lb_connected(void);

// Trace the card outline with the red light until stopped or time is up. Blocks. The engraving
// beam stays off. lens is the path of a .cor file, which must load.
bool lb_red_card(double width, double height, double seconds, const char *lens, const LbStop *stop, char **error);

// FIRES THE ENGRAVING LASER. Call only from a deliberate act by the person at the machine. Blocks.
// progress gets seconds done and seconds expected, on the calling thread.
bool lb_engrave(const LbJob *job, const char *lens, const LbStop *stop,
                void (*progress)(double done, double total, void *context), void *context, char **error);
