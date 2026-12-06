import esphome.codegen as cg
from esphome.components import ble_client
import esphome.config_validation as cv
from esphome.const import CONF_ID, CONF_MODEL

CODEOWNERS = ["@garshany"]
DEPENDENCIES = ["ble_client"]
MULTI_CONF = True

CONF_TION_IQ_ID = "tion_iq_id"
CONF_PERSISTENT_CONNECTION = "persistent_connection"
CONF_BATCH_TIMEOUT = "batch_timeout"
CONF_FILTER_REMIND_DAYS = "filter_remind_days"

MODELS = {
    "iq200": False,
    "iq400": True,
}

tion_iq_ns = cg.esphome_ns.namespace("tion_iq")
TionIqComponent = tion_iq_ns.class_(
    "TionIqComponent", cg.PollingComponent, ble_client.BLEClientNode
)

CONFIG_SCHEMA = (
    cv.Schema(
        {
            cv.GenerateID(): cv.declare_id(TionIqComponent),
            cv.Optional(CONF_MODEL, default="iq200"): cv.one_of(*MODELS, lower=True),
            cv.Optional(CONF_PERSISTENT_CONNECTION, default=False): cv.boolean,
            cv.Optional(
                CONF_BATCH_TIMEOUT, default="150ms"
            ): cv.positive_time_period_milliseconds,
            cv.Optional(CONF_FILTER_REMIND_DAYS, default=5): cv.int_range(
                min=0, max=180
            ),
        }
    )
    .extend(ble_client.BLE_CLIENT_SCHEMA)
    .extend(cv.polling_component_schema("30s"))
)


async def to_code(config):
    var = cg.new_Pvariable(config[CONF_ID])
    await cg.register_component(var, config)
    await ble_client.register_ble_node(var, config)

    cg.add(var.set_is_iq400(MODELS[config[CONF_MODEL]]))
    cg.add(var.set_persistent_connection(config[CONF_PERSISTENT_CONNECTION]))
    cg.add(var.set_batch_timeout(config[CONF_BATCH_TIMEOUT]))
    cg.add(var.set_filter_remind_days(config[CONF_FILTER_REMIND_DAYS]))
