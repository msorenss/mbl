import SettingsSections from "../../components/SettingsSections";
import { Hardware } from "./Hardware";
import { Workers } from "./Workers";

/** Encoding on this server, and the workers and storage nodes that help it. */
export default function HardwareAdmin() {
  return (
    <SettingsSections
      title="Hardware & transcoding"
      intro="Encoders and decoders on this server, the NPU, self-tests, and the workers and storage nodes that help it."
      label="Hardware groups"
      sections={[
        {
          id: "encoding",
          label: "This server",
          icon: "hardware",
          description: "Detected GPUs and decoders, transcode capacity, the NPU and self-tests.",
          content: () => <Hardware embedded />,
        },
        {
          id: "workers",
          label: "Workers & nodes",
          icon: "workers",
          description: "GPU transcode workers and storage nodes paired with this server.",
          content: () => <Workers embedded />,
        },
      ]}
    />
  );
}
