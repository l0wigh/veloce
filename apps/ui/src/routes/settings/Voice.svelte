<script lang="ts">
  import * as app from "../../lib/stores";
  import { t } from "./messages";
  import SettingsPage from "./SettingsPage.svelte";
  import VoicePanel from "./VoicePanel.svelte";
</script>

<SettingsPage title={t("voice")}>
  <VoicePanel voice={app.voice} />
</SettingsPage>
