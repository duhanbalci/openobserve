// Fork addition (2026-12-12), not part of upstream.

import { describe, expect, it } from "vitest";
import { createI18n } from "vue-i18n";
import en from "@/locales/languages/en-US.json";
import {
  generateDestinationUrl,
  generatePrebuiltMetadata,
  getPrebuiltConfig,
  isPrebuiltType,
  PREBUILT_DESTINATION_TYPES,
  templateChannelFor,
} from "./index";
import {
  telegramChatId,
  telegramConfig,
  telegramMetadata,
  telegramSendMessageUrl,
  telegramTokenFromUrl,
  withTelegramTarget,
} from "./telegram";

const field = (key: string) => telegramConfig.credentialFields.find((f) => f.key === key)!;
const valid = (key: string, value: string) => field(key).validator!(value) === true;

describe("Telegram prebuilt destination", () => {
  it("is offered in the destination catalog", () => {
    expect(isPrebuiltType("telegram")).toBe(true);
    expect(getPrebuiltConfig("telegram")).toBe(telegramConfig);
    expect(PREBUILT_DESTINATION_TYPES.map((t) => t.id)).toContain("telegram");
  });

  it("posts to the bot's sendMessage URL", () => {
    expect(generateDestinationUrl("telegram", { botToken: " 123:AbC-d_e " })).toBe(
      "https://api.telegram.org/bot123:AbC-d_e/sendMessage",
    );
    expect(generateDestinationUrl("telegram", {})).toBe("");
    expect(telegramSendMessageUrl("")).toBe("");
  });

  it("reads the token back from a saved URL, and nothing from any other URL", () => {
    expect(telegramTokenFromUrl("https://api.telegram.org/bot123:AbC-d_e/sendMessage")).toBe(
      "123:AbC-d_e",
    );
    expect(telegramTokenFromUrl("https://example.com/bot123:AbC/sendMessage")).toBe("");
    expect(telegramTokenFromUrl("https://api.telegram.org/bot123:AbC/getMe")).toBe("");
    expect(telegramTokenFromUrl(undefined)).toBe("");
  });

  it("stores the chat and the topic as destination metadata", () => {
    expect(generatePrebuiltMetadata("telegram", { chatId: " -1001234 ", threadId: "42" })).toEqual({
      chat_id: "-1001234",
      message_thread_id: "42",
    });
    expect(telegramMetadata({ chatId: "@alerts", threadId: " " })).toEqual({ chat_id: "@alerts" });
  });

  it("never stores the bot token in metadata", () => {
    const metadata = generatePrebuiltMetadata("telegram", { botToken: "123:secret", chatId: "1" });
    expect(JSON.stringify(metadata)).not.toContain("secret");
  });

  it("sends a numeric chat id as a number and a channel username as text", () => {
    expect(telegramChatId("-1001234567890")).toBe(-1001234567890);
    expect(telegramChatId("@korzio_alerts")).toBe("@korzio_alerts");
  });

  it("adds the chat and topic to a rendered body", () => {
    expect(withTelegramTarget({ text: "hi" }, { chatId: "7", threadId: "3" })).toEqual({
      text: "hi",
      chat_id: 7,
      message_thread_id: 3,
    });
    expect(withTelegramTarget({ text: "hi" }, { chatId: "@a" })).toEqual({
      text: "hi",
      chat_id: "@a",
    });
  });

  it("is rendered by the server's telegram channel", () => {
    expect(templateChannelFor("telegram", "https://api.telegram.org/bot1:x/sendMessage")).toBe(
      "telegram",
    );
  });

  it("accepts a bot token of the id:secret shape only", () => {
    expect(valid("botToken", "123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11")).toBe(true);
    expect(valid("botToken", "no-colon")).toBe(false);
    expect(valid("botToken", "123:abc/../x")).toBe(false);
    expect(valid("botToken", "123: abc")).toBe(false);
  });

  it("accepts a numeric chat id or a channel username", () => {
    expect(valid("chatId", "-1001234567890")).toBe(true);
    expect(valid("chatId", "123")).toBe(true);
    expect(valid("chatId", "@korzio_alerts")).toBe(true);
    expect(valid("chatId", "korzio alerts")).toBe(false);
    expect(valid("chatId", "t.me/korzio")).toBe(false);
  });

  it("accepts an empty or numeric topic id", () => {
    expect(valid("threadId", "")).toBe(true);
    expect(valid("threadId", "42")).toBe(true);
    expect(valid("threadId", "general")).toBe(false);
  });

  it("has field texts the i18n compiler accepts", () => {
    const i18n = createI18n({ legacy: false, locale: "en", messages: { en } });
    const keys = telegramConfig.credentialFields.flatMap((f) => [f.labelKey, f.hintKey!]);
    keys.push(
      "alerts.prebuiltDestinations.invalidTelegramBotToken",
      "alerts.prebuiltDestinations.invalidTelegramChatId",
      "alerts.prebuiltDestinations.invalidTelegramThreadId",
      "alert_destinations.prebuilt.telegramDescription",
    );
    for (const key of keys) {
      const text = i18n.global.t(key);
      expect(text, key).not.toBe(key);
      expect(text, key).not.toContain("{");
    }
    expect(i18n.global.t("alerts.prebuiltDestinations.telegramBotTokenHelp")).toContain(
      "@BotFather",
    );
  });
});
