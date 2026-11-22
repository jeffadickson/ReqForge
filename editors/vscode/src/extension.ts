import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
} from "vscode-languageclient/node";

let client: LanguageClient | undefined;

function buildClient(): LanguageClient {
  const cfg = vscode.workspace.getConfiguration("reqforge");
  const command = cfg.get<string>("executablePath", "reqforge") || "reqforge";
  const configPath = cfg.get<string>("configPath", "").trim();
  const logFile = cfg.get<string>("logFile", "").trim();

  const args: string[] = [];
  if (configPath.length > 0) {
    args.push("--config", configPath);
  }
  if (logFile.length > 0) {
    args.push("--log-file", logFile, "--log-level", "debug");
  }
  args.push("lsp");

  const serverOptions: ServerOptions = {
    command,
    args,
  };

  const clientOptions: LanguageClientOptions = {
    documentSelector: [
      { scheme: "file", language: "rust" },
      { scheme: "file", language: "python" },
      { scheme: "file", language: "c" },
      { scheme: "file", language: "cpp" },
      { scheme: "file", language: "csharp" },
      { scheme: "file", language: "systemverilog" },
      { scheme: "file", language: "verilog" },
      { scheme: "file", language: "markdown" },
      { scheme: "file", language: "restructuredtext" },
      { scheme: "file", pattern: "**/*.sdoc" },
      { scheme: "file", pattern: "**/*.sv" },
      { scheme: "file", pattern: "**/*.svh" },
    ],
    synchronize: {
      fileEvents: vscode.workspace.createFileSystemWatcher(
        "**/{reqforge.toml,reqforge.json,*.md,*.sdoc,*.rst,spec.lock,waivers.toml}"
      ),
    },
  };

  return new LanguageClient(
    "reqforge",
    "ReqForge Language Server",
    serverOptions,
    clientOptions
  );
}

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  client = buildClient();
  await client.start();

  context.subscriptions.push(
    vscode.commands.registerCommand("reqforge.restartServer", async () => {
      if (client) {
        await client.stop();
      }
      client = buildClient();
      await client.start();
      vscode.window.showInformationMessage("ReqForge Language Server restarted.");
    })
  );
}

export async function deactivate(): Promise<void> {
  if (client) {
    await client.stop();
    client = undefined;
  }
}
