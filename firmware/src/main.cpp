// Loadmeter firmware (ESP32-C3 Super Mini)
//
// Receives load values from a PC daemon over native USB CDC and outputs
// them as an 8-bit PWM duty cycle on PWM_PIN. The onboard LED mirrors the
// value (inverted, it is active low) for debugging.
//
// Protocol: ASCII lines terminated by '\n' ('\r' is ignored).
//   "id"          -> "loadmeter 1"   (firmware handshake)
//   "load <0-255>" -> "ok <n>"        (set PWM duty)
//   anything else -> "err cmd" | "err parse" | "err range" | "err overflow"

#include <Arduino.h>
#include <esp_task_wdt.h>

// --- Configuration ---------------------------------------------------------

constexpr int PWM_PIN = 10;  // final output
// ponytail: GPIO8 is the Super Mini's onboard LED (active low): debug mirror of the duty
constexpr int LED_PIN = 8;
constexpr int PWM_FREQ = 20000;  // Hz
constexpr int PWM_BITS = 8;
constexpr int PWM_MAX = (1 << PWM_BITS) - 1;

// Longest valid line is "load 255" (8 chars); the rest is headroom.
constexpr size_t LINE_MAX_LEN = 32;

// No valid "load" within this time (daemon crashed/unplugged) -> PWM_PIN duty 0.
constexpr uint32_t FAILSAFE_MS = 2000;

// Hardware watchdog: reset the board if loop() hangs for this long.
constexpr uint32_t WDT_S = 5;

// --- State -----------------------------------------------------------------

static char line[LINE_MAX_LEN];  // line being assembled
static size_t len = 0;           // bytes currently in `line`
static bool overflow = false;    // current line too long, discard until '\n'
static uint32_t lastLoad = 0;    // millis() of last valid load; 0 = output idle

// --- Command handling ------------------------------------------------------

// Parses and executes one complete, NUL-terminated line.
static void handle(const char* s) {
  if (strcmp(s, "id") == 0) {
    Serial.println("loadmeter 1");
    return;
  }

  if (strncmp(s, "load ", 5) == 0) {
    char* end;
    errno = 0;
    long d = strtol(s + 5, &end, 10);

    // Strict: must contain a number and nothing after it.
    if (end == s + 5 || *end != '\0' || errno) {
      Serial.println("err parse");
      return;
    }
    if (d < 0 || d > PWM_MAX) {
      Serial.println("err range");
      return;
    }

    ledcWrite(PWM_PIN, d);
    ledcWrite(LED_PIN, PWM_MAX - d);  // active low: brighter LED = higher load
    lastLoad = millis();
    Serial.print("ok ");
    Serial.println(d);
    return;
  }

  Serial.println("err cmd");
}

// --- Arduino entry points --------------------------------------------------

void setup() {
  Serial.begin(115200);  // native USB CDC, no UART bridge
  ledcAttach(PWM_PIN, PWM_FREQ, PWM_BITS);
  ledcWrite(PWM_PIN, 0);  // known-safe output at boot
  ledcAttach(LED_PIN, PWM_FREQ, PWM_BITS);
  ledcWrite(LED_PIN, PWM_MAX);  // LED off (active low)

  Serial.println("boot");

  // Arm the watchdog for the loop task (reconfigure if the core already set it up).
  const esp_task_wdt_config_t cfg = {
      .timeout_ms = WDT_S * 1000,
      .idle_core_mask = 0,
      .trigger_panic = true,
  };

  if (esp_task_wdt_reconfigure(&cfg) != ESP_OK) {
    esp_task_wdt_init(&cfg);
  }

  esp_task_wdt_add(NULL);
}

void loop() {
  esp_task_wdt_reset();

  // Non-blocking, fixed-size line assembly (no String, no heap).
  while (Serial.available()) {
    char c = Serial.read();

    if (c == '\r') {
      continue;
    }

    if (c == '\n') {
      if (overflow) {
        Serial.println("err overflow");
      } else if (len) {  // ignore empty lines
        line[len] = '\0';
        handle(line);
      }
      len = 0;
      overflow = false;
    } else if (len < LINE_MAX_LEN - 1) {
      line[len++] = c;
    } else {
      overflow = true;  // line too long: drop the rest until '\n'
    }
  }

  // Failsafe: daemon went silent, output to 0 and LED off.
  if (lastLoad && millis() - lastLoad > FAILSAFE_MS) {
    ledcWrite(PWM_PIN, 0);
    ledcWrite(LED_PIN, PWM_MAX);
    lastLoad = 0;
  }
}
