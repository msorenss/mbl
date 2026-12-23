import client from "../api/client";

/** Turns a source built into MBL on or off. Its settings are read first and sent back. */
export async function setBuiltInSource(id: string, enabled: boolean): Promise<void> {
  const path = { params: { path: { id } } };
  const current = await client.GET("/api/v1/plugins/{id}", path);
  if (!current.data) throw current.error;
  const result = await client.PATCH("/api/v1/plugins/{id}", {
    ...path,
    body: { enabled, settings: current.data.settings ?? {} },
  });
  if (result.error) throw result.error;
}
