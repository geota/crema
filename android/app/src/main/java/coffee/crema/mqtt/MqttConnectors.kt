package coffee.crema.mqtt

/** The MQTT client for this build: HiveMQ's (#827). */
object MqttConnectors {
    val default: MqttConnector = MqttConnector { options, events -> HiveMqttClient(options, events) }
}
