import { test, expect, type Page } from "@playwright/test";

// Renders every main state for visual review. Set SHOTS_DIR to keep the
// images (they are not committed).
const dir = process.env.SHOTS_DIR;

async function shot(page: Page, name: string) {
  await page.evaluate(() => document.fonts.ready);
  if (dir) await page.screenshot({ path: `${dir}/${name}.png` });
}

const scenarios = [
  "first-launch",
  "disconnected",
  "authenticating",
  "connecting",
  "connected",
  "reconnecting",
  "server-unavailable",
  "unsupported-policy",
  "unauthorized",
] as const;

for (const theme of ["light", "dark"] as const) {
  for (const s of scenarios) {
    test(`main ${s} ${theme}`, async ({ page }) => {
      await page.goto(`/?scenario=${s}&theme=${theme}&lang=ko`);
      await expect(page.getByTestId("status")).toBeVisible();
      await shot(page, `main-${s}-${theme}`);
    });
  }
  test(`settings ${theme}`, async ({ page }) => {
    await page.goto(`/?scenario=rules&theme=${theme}&lang=ko`);
    await page.getByRole("button", { name: "설정" }).click();
    await expect(page.getByTestId("routing-section")).toBeVisible();
    await shot(page, `settings-top-${theme}`);
    await page.getByTestId("routing-section").scrollIntoViewIfNeeded();
    await page.evaluate(() => document.querySelector("[data-testid=routing-section]")?.scrollIntoView({ block: "start" }));
    await shot(page, `settings-routing-${theme}`);
    await page.evaluate(() => {
      const el = document.querySelector("[data-testid=settings-scroll]")!;
      el.scrollTop = el.scrollHeight;
    });
    await shot(page, `settings-bottom-${theme}`);
  });
  test(`auth dialog ${theme}`, async ({ page }) => {
    await page.goto(`/?scenario=first-launch&theme=${theme}&lang=ko`);
    await page.getByRole("button", { name: "설치" }).click();
    await page.getByRole("button", { name: "연결", exact: true }).click();
    await expect(page.getByTestId("auth-dialog")).toBeVisible();
    await shot(page, `auth-logon-${theme}`);
    await page.getByLabel("HEMOS ID").fill("hemos");
    await page.getByLabel("비밀번호", { exact: true }).fill("wrong");
    await page.getByRole("button", { name: "연결", exact: true }).last().click();
    await expect(page.getByTestId("auth-error")).toBeVisible();
    await shot(page, `auth-invalid-${theme}`);
    // The one-time-code prompt only appears for MFA-enrolled accounts (connect=mfa).
    await page.goto(`/?scenario=first-launch&theme=${theme}&lang=ko&connect=mfa`);
    await page.getByRole("button", { name: "설치" }).click();
    await page.getByRole("button", { name: "연결", exact: true }).click();
    await page.getByLabel("HEMOS ID").fill("hemos");
    await page.getByLabel("비밀번호", { exact: true }).fill("secret");
    await page.getByRole("button", { name: "연결", exact: true }).last().click();
    await expect(page.getByLabel("인증 코드")).toBeVisible();
    await shot(page, `auth-mfa-${theme}`);
  });
  test(`rule dialog ${theme}`, async ({ page }) => {
    await page.goto(`/?scenario=rules&theme=${theme}&lang=ko`);
    await page.getByTestId("routing-row").click();
    await page.getByTestId("add-rule").click();
    await page.getByLabel("도메인 또는 CIDR").fill("141.223.0.0/16");
    await page.getByRole("radio", { name: "VPN 제외" }).click();
    await expect(page.getByTestId("rule-conflicts")).toBeVisible();
    await shot(page, `rule-conflict-${theme}`);
    await page.getByLabel("도메인 또는 CIDR").fill("a*.example.com");
    await expect(page.getByTestId("rule-hint")).toContainText("형식이 아닙니다");
    await shot(page, `rule-invalid-${theme}`);
  });
}

test("english connected", async ({ page }) => {
  await page.goto(`/?scenario=connected&theme=light&lang=en`);
  await expect(page.getByTestId("status")).toHaveText("Connected");
  await shot(page, "main-connected-en");
});

test("full tunnel settings", async ({ page }) => {
  await page.goto(`/?scenario=full&theme=light&lang=ko`);
  await page.getByTestId("routing-row").click();
  await expect(page.getByTestId("full-note")).toBeVisible();
  await shot(page, "settings-full");
});

test("diagnostics and licenses", async ({ page }) => {
  await page.goto(`/?scenario=server-unavailable&theme=light&lang=ko`);
  await page.getByRole("button", { name: "설정" }).click();
  await page.getByRole("button", { name: "진단 정보" }).click();
  await expect(page.getByTestId("diagnostics-text")).toContainText("server_unavailable");
  await shot(page, "diagnostics");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "오픈소스 라이선스" }).click();
  await expect(page.getByTestId("licenses-dialog")).toContainText("OpenConnect");
  await shot(page, "licenses");
});

test("keyring unavailable", async ({ page }) => {
  await page.goto(`/?scenario=keyring-unavailable&theme=light&lang=ko`);
  await page.getByRole("button", { name: "설정" }).click();
  await page.evaluate(() => {
    const el = document.querySelector("[data-testid=settings-scroll]")!;
    el.scrollTop = el.scrollHeight;
  });
  await expect(page.getByText("사용할 수 없음")).toBeVisible();
  await shot(page, "settings-keyring");
});
