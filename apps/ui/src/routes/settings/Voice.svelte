<script lang="ts">
  import { voice } from "../../lib/stores";
  import { t } from "./messages";
  import SettingsPage from "./SettingsPage.svelte";
  import VoicePanel from "./VoicePanel.svelte";
</script>

<SettingsPage title={t("voice")}>
  <VoicePanel {voice} />
</SettingsPage>
