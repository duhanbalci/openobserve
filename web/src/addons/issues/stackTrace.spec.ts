// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

import { describe, expect, it } from "vitest";

import { parseStackTrace } from "./stackTrace";

const SIMPLE = [
  "NATS.Client.Core.NatsException: can not connect uris: nats://nats:4222",
  "   at NATS.Client.JetStream.NatsJSContext.JSRequestAsync[TRequest,TResponse](String subject, TRequest request)",
  "   at App.Messaging.TopologyApplier.ApplyAsync(INatsJSContext js, CancellationToken ct) in /src/App/Messaging/TopologyApplier.cs:line 47",
].join("\n");

const NESTED = [
  "App.CredentialDecryptionException: Stored credential could not be decrypted.",
  " ---> System.Security.Cryptography.CryptographicException: Padding is invalid and cannot be removed.",
  "   at System.Security.Cryptography.SymmetricPadding.GetPaddingLength(ReadOnlySpan`1 block)",
  "   at App.Persistence.EncryptedStringConverter.Decrypt(String cipherText) in /src/App/Persistence/EncryptedStringConverter.cs:line 78",
  "   --- End of inner exception stack trace ---",
  "   at App.Persistence.EncryptedStringConverter.Decrypt(String cipherText) in /src/App/Persistence/EncryptedStringConverter.cs:line 83",
  "   at Microsoft.EntityFrameworkCore.Query.Internal.SingleQueryingEnumerable`1.AsyncEnumerator.MoveNextAsync()",
].join("\n");

describe("parseStackTrace", () => {
  it("reads the exception and its frames", () => {
    const [exception, ...rest] = parseStackTrace(SIMPLE)!;
    expect(rest).toEqual([]);
    expect(exception.type).toBe("NATS.Client.Core.NatsException");
    expect(exception.message).toBe("can not connect uris: nats://nats:4222");
    expect(exception.frames).toHaveLength(2);
    expect(exception.frames[1]).toEqual({
      method: "App.Messaging.TopologyApplier.ApplyAsync(INatsJSContext js, CancellationToken ct)",
      file: "/src/App/Messaging/TopologyApplier.cs",
      line: 47,
      inApp: true,
    });
  });

  it("marks a frame without a source file as not the application's", () => {
    const [exception] = parseStackTrace(SIMPLE)!;
    expect(exception.frames[0].file).toBeNull();
    expect(exception.frames[0].line).toBeNull();
    expect(exception.frames[0].inApp).toBe(false);
  });

  it("gives each exception of a chain its own frames", () => {
    const [outer, inner, ...rest] = parseStackTrace(NESTED)!;
    expect(rest).toEqual([]);
    expect(outer.type).toBe("App.CredentialDecryptionException");
    expect(outer.message).toBe("Stored credential could not be decrypted.");
    expect(outer.frames.map((frame) => frame.line)).toEqual([83, null]);
    expect(inner.type).toBe("System.Security.Cryptography.CryptographicException");
    expect(inner.message).toBe("Padding is invalid and cannot be removed.");
    expect(inner.frames.map((frame) => frame.line)).toEqual([null, 78]);
  });

  it("keeps a message that runs over several lines", () => {
    const text = ["App.ValidationException: first line", "second line", "   at App.Run()"].join(
      "\n",
    );
    const [exception] = parseStackTrace(text)!;
    expect(exception.message).toBe("first line\nsecond line");
    expect(exception.frames).toHaveLength(1);
  });

  it("treats every frame as the application's when none names a source file", () => {
    const text = ["App.Failure: boom", "   at App.Run()", "   at System.Thread.Start()"].join("\n");
    const [exception] = parseStackTrace(text)!;
    expect(exception.frames.map((frame) => frame.inApp)).toEqual([true, true]);
  });

  it("reads a message that contains a colon", () => {
    const text = [
      "System.Net.Http.HttpRequestException: Name not known (host:5080)",
      "   at A.B()",
    ].join("\n");
    const [exception] = parseStackTrace(text)!;
    expect(exception.type).toBe("System.Net.Http.HttpRequestException");
    expect(exception.message).toBe("Name not known (host:5080)");
  });

  it("returns null for text that is not a .NET stack trace", () => {
    expect(parseStackTrace("")).toBeNull();
    expect(parseStackTrace("something went wrong")).toBeNull();
    expect(
      parseStackTrace(
        "Error: boom\n    at run (/app/index.js:10:5)\n    at main (/app/index.js:20:1)",
      ),
    ).toBeNull();
  });
});
