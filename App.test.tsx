// The Rust root tested from TypeScript: `nsh test` runs this file in a
// headless runner it builds with the crate, and `open(".")` starts the root
// (`nsh.json` "root").
import { expect, open, test } from "nsh/test";

test("shows the TV box screens and navigates the sidebar", async () => {
  const app = await open(".");
  expect(app.texts()).toContain("配置源");
  expect(app.texts()).toContain("添加源");
  expect(app.texts()).toContain("已保存的源");

  await app.press("浏览");
  expect(app.texts()).toContain("尚未打开站点：从左侧选择一个站点");

  await app.press("搜索");
  expect(app.texts()).toContain("输入关键词开始搜索");

  await app.press("收藏与历史");
  expect(app.texts()).toContain("还没有收藏");
  await app.press("历史");
  expect(app.texts()).toContain("还没有观看历史");

  await app.press("设置与诊断");
  expect(app.texts()).toContain("设置 / 诊断");
  expect(app.texts()).toContain("运行诊断");
  expect(app.texts()).toContain("默认播放器");
  expect(app.texts()).toContain("内置播放器");
  expect(app.texts()).toContain("MPV 播放器");
});
