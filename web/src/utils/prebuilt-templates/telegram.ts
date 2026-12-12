// Copyright 2026 OpenObserve Inc.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

// Fork addition (2026-12-12), not part of upstream.

import { raw } from "@/types/i18n";
import { PrebuiltConfig, PrebuiltType } from "./types";

/** Destination metadata keys the server's Telegram renderer reads. */
export const TELEGRAM_CHAT_ID_KEY = "chat_id";
export const TELEGRAM_THREAD_ID_KEY = "message_thread_id";
/** The built-in card template; the server sends it for the shipped `prebuilt_telegram`. */
export const TELEGRAM_CARD_TEMPLATE = "prebuilt_default";

const TELEGRAM_API = "https://api.telegram.org";
const TOKEN_IN_URL = /^https:\/\/api\.telegram\.org\/bot([^/]+)\/sendMessage$/;

/** The Bot API `sendMessage` URL of a bot; empty without a token. */
export function telegramSendMessageUrl(botToken: unknown): string {
  const token = String(botToken ?? "").trim();
  return token ? `${TELEGRAM_API}/bot${token}/sendMessage` : "";
}

/** The bot token inside a saved `sendMessage` URL; empty for any other URL. */
export function telegramTokenFromUrl(url: unknown): string {
  return TOKEN_IN_URL.exec(String(url ?? "").trim())?.[1] ?? "";
}

/** A numeric chat id as a number, `@channelusername` as text: what `sendMessage` takes. */
export function telegramChatId(chatId: unknown): number | string {
  const value = String(chatId ?? "").trim();
  return /^-?\d+$/.test(value) ? Number(value) : value;
}

/** Chat and topic as destination metadata; an empty topic is left out. */
export function telegramMetadata(credentials: Record<string, any>): Record<string, string> {
  const metadata: Record<string, string> = {};
  const chatId = String(credentials.chatId ?? "").trim();
  const threadId = String(credentials.threadId ?? "").trim();
  if (chatId) metadata[TELEGRAM_CHAT_ID_KEY] = chatId;
  if (threadId) metadata[TELEGRAM_THREAD_ID_KEY] = threadId;
  return metadata;
}

/** Adds the chat and topic to a rendered `sendMessage` body, as the server does at send time. */
export function withTelegramTarget<T extends Record<string, any>>(
  payload: T,
  credentials: Record<string, any> | undefined,
): T {
  const metadata = telegramMetadata(credentials ?? {});
  const target: Record<string, unknown> = {};
  if (metadata[TELEGRAM_CHAT_ID_KEY]) {
    target.chat_id = telegramChatId(metadata[TELEGRAM_CHAT_ID_KEY]);
  }
  if (metadata[TELEGRAM_THREAD_ID_KEY]) {
    target.message_thread_id = Number(metadata[TELEGRAM_THREAD_ID_KEY]);
  }
  return { ...payload, ...target };
}

/**
 * The server sends the built-in card for this template (its Telegram renderer); the body here is
 * the shipped copy and is only what a raw preview shows.
 */
export const telegramTemplate = {
  name: "prebuilt_telegram",
  body: JSON.stringify(
    {
      chat_id: "{chat_id}",
      text: "[{alert_status}] {alert_name}\nStream: {stream_name}\n{alert_url}",
    },
    null,
    2,
  ),
  type: "http" as const,
  isDefault: false,
};

export const telegramConfig: PrebuiltConfig = {
  templateName: "prebuilt_telegram",
  templateBody: telegramTemplate.body,
  headers: {
    "Content-Type": "application/json",
  },
  method: "post",
  credentialFields: [
    {
      key: "botToken",
      labelKey: "alerts.prebuiltDestinations.telegramBotToken",
      type: "password",
      required: true,
      hintKey: "alerts.prebuiltDestinations.telegramBotTokenHelp",
      validator: (token: string) =>
        /^[^\s/]+:[^\s/]+$/.test(token.trim()) || {
          key: "alerts.prebuiltDestinations.invalidTelegramBotToken",
        },
    },
    {
      key: "chatId",
      labelKey: "alerts.prebuiltDestinations.telegramChatId",
      type: "text",
      required: true,
      hintKey: "alerts.prebuiltDestinations.telegramChatIdHelp",
      validator: (chatId: string) =>
        /^(-?\d+|@\w+)$/.test(chatId.trim()) || {
          key: "alerts.prebuiltDestinations.invalidTelegramChatId",
        },
    },
    {
      key: "threadId",
      labelKey: "alerts.prebuiltDestinations.telegramThreadId",
      type: "text",
      required: false,
      hintKey: "alerts.prebuiltDestinations.telegramThreadIdHelp",
      validator: (threadId: string) =>
        /^\d*$/.test(threadId.trim()) || {
          key: "alerts.prebuiltDestinations.invalidTelegramThreadId",
        },
    },
  ],
};

export const telegramDestinationType: PrebuiltType = {
  id: "telegram",
  name: raw("Telegram"),
  descriptionKey: "alert_destinations.prebuilt.telegramDescription",
  icon: "telegram",
  popular: true,
  category: "messaging",
};
