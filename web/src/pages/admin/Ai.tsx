import { createResource, Show } from "solid-js";
import client from "../../api/client";
import AiEngines from "../../components/AiEngines";
import AssistantSettings from "../../components/AssistantSettings";
import HailoModels from "../../components/HailoModels";
import HailoOllama from "../../components/HailoOllama";
import NpuLog from "../../components/NpuLog";
import ServerVoices from "../../components/ServerVoices";
import SettingsSections from "../../components/SettingsSections";
import { AiAgents } from "./AiAgents";
import { hardwareSections } from "./Hardware";

/** Everything AI in one place: the assistant, outside agents, the engines and models, voices. */
export default function Ai() {
  const [report] = createResource(async () => {
    const { data } = await client.GET("/api/v1/hw/report");
    return data ?? null;
  });
  const hasHailo = () => {
    const rep = report();
    return rep ? hardwareSections(rep).hailo : false;
  };

  return (
    <SettingsSections
      title="AI"
      intro="The built-in assistant, outside AI agents, the engines that describe scenes and hear speech, and the voices that read aloud."
      label="AI groups"
      sections={[
        {
          id: "assistant",
          label: "Assistant",
          icon: "chat",
          description: "The AI model behind the chat, the watch companion and who may use it.",
          content: () => <AssistantSettings />,
        },
        {
          id: "agents",
          label: "Agents & MCP",
          icon: "ai-agents",
          description: "Tokens and ready-made setups for outside AI agents, and what they did.",
          content: () => <AiAgents embedded />,
        },
        {
          id: "engines",
          label: "Engines & models",
          icon: "hardware",
          description: "Scene descriptions, object detection and speech recognition.",
          content: () => (
            <>
              <Show when={hasHailo()}>
                <HailoModels />
                <HailoOllama />
              </Show>
              <AiEngines />
              <Show when={report.state === "ready" && !hasHailo()}>
                <NpuLog ai />
              </Show>
            </>
          ),
        },
        {
          id: "voices",
          label: "Voices",
          icon: "language",
          description: "Server voices that read the assistant and the companion aloud.",
          content: () => <ServerVoices />,
        },
      ]}
    />
  );
}
